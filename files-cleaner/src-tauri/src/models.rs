//! A model is installed exactly when its file exists: it downloads into `.part`
//! and is moved only once its SHA-256 matches, so the state can always be read
//! from the folder. The user's own model has no known hash, so it must describe
//! a sample file instead.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::{downloads, Host};
use files_cleaner_core::{self as core, SettingChange};
use files_cleaner_grouping as grouping;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const STATUS_EVENT: &str = "grouping-models";

/// So progress doesn't flood the UI.
const STATUS_EVERY: Duration = Duration::from_millis(250);

/// Pinned at a revision, never a branch, so the hash keeps matching.
#[derive(Clone)]
pub struct Model {
    /// For error messages: "the file-reading model".
    pub role: String,
    pub name: String,
    pub file_name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// The file-reading model first, then the comparison model.
pub fn default_models() -> [Model; 2] {
    [
        Model {
            role: "file-reading model".to_string(),
            name: "Qwen2.5-1.5B-Instruct".to_string(),
            file_name: "qwen2.5-1.5b-instruct-q4_k_m.gguf".to_string(),
            url: "https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF/resolve/91cad51170dc346986eccefdc2dd33a9da36ead9/qwen2.5-1.5b-instruct-q4_k_m.gguf".to_string(),
            size: 1_117_320_736,
            sha256: "6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e".to_string(),
        },
        Model {
            role: "comparison model".to_string(),
            name: "Qwen3-Embedding-0.6B".to_string(),
            file_name: "Qwen3-Embedding-0.6B-Q8_0.gguf".to_string(),
            url: "https://huggingface.co/Qwen/Qwen3-Embedding-0.6B-GGUF/resolve/370f27d7550e0def9b39c1f16d3fbaa13aa67728/Qwen3-Embedding-0.6B-Q8_0.gguf".to_string(),
            size: 639_150_592,
            sha256: "06507c7b42688469c4e7298b0a1e16deff06caf291cf0a5b278c308249c3e439".to_string(),
        },
    ]
}

const CUSTOM_FOLDER: &str = "custom";
const SOURCE_FILE: &str = "source.json";

/// Checked between reads, so pause and cancel take effect quickly.
const RUN: u8 = 0;
const PAUSE: u8 = 1;
const CANCEL: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    NotInstalled,
    Downloading,
    Paused,
    Installed,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub state: State,
    pub downloaded: u64,
    pub total: u64,
    pub error: Option<String>,
    pub models: Vec<ModelStatus>,
    /// `None` when the user picked none.
    pub custom: Option<CustomStatus>,
    pub custom_error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CustomState {
    Downloading,
    Paused,
    Checking,
    Installed,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomStatus {
    pub state: CustomState,
    pub name: String,
    pub link: String,
    pub downloaded: u64,
    pub total: u64,
    pub sha256: Option<String>,
    /// The partial file while downloading.
    pub path: Option<PathBuf>,
    pub in_use: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Source {
    link: String,
    url: String,
    file_name: String,
    size: u64,
    /// Set once it's checked and moved into place.
    sha256: Option<String>,
}

struct Target<'a> {
    role: &'a str,
    url: &'a str,
    size: u64,
    file: PathBuf,
    partial: PathBuf,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatus {
    pub name: String,
    pub size: u64,
    /// The partial file while downloading; `None` when neither is on disk.
    pub path: Option<PathBuf>,
}

pub struct GroupingModels {
    host: Host,
    folder: PathBuf,
    models: [Model; 2],
    send: Box<dyn Fn(&Status) + Send + Sync>,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    running: Option<Arc<AtomicU8>>,
    error: Option<String>,
    custom_running: Option<Arc<AtomicU8>>,
    checking: bool,
    custom_error: Option<String>,
}

enum Stopped {
    Asked,
    Failed(String),
    Refused(String),
}

impl GroupingModels {
    pub fn new(
        host: Host,
        folder: PathBuf,
        models: [Model; 2],
        send: Box<dyn Fn(&Status) + Send + Sync>,
    ) -> Self {
        GroupingModels {
            host,
            folder,
            models,
            send,
            inner: Mutex::new(Inner::default()),
        }
    }

    pub fn installed(&self) -> bool {
        self.models.iter().all(|model| self.file(model).is_file())
    }

    /// Both must be installed. `describing_model` is the picked one's link, or
    /// `None` for the default.
    pub fn files(&self, describing_model: Option<&str>) -> Result<(PathBuf, PathBuf), String> {
        if !self.installed() {
            return Err("Download the grouping models first".to_string());
        }
        let describing = match describing_model {
            None => self.file(&self.models[0]),
            Some(link) => self
                .source()
                .filter(|source| source.link == link)
                .map(|source| self.custom_file(&source))
                .filter(|file| file.is_file())
                .ok_or("The model you picked to describe files isn't downloaded. Pick it again in Settings, or use the default.")?,
        };
        Ok((describing, self.file(&self.models[1])))
    }

    pub fn status(&self) -> Status {
        let inner = self.inner.lock().unwrap();
        self.status_of(&inner)
    }

    fn status_of(&self, inner: &Inner) -> Status {
        let total = self.models.iter().map(|model| model.size).sum();
        let downloaded = self.models.iter().map(|model| self.on_disk(model)).sum();
        let state = match inner
            .running
            .as_ref()
            .map(|asked| asked.load(Ordering::SeqCst))
        {
            Some(RUN) => State::Downloading,
            Some(PAUSE) => State::Paused,
            // Its files go once its thread sees the cancel.
            Some(_) => {
                return Status {
                    state: State::NotInstalled,
                    downloaded: 0,
                    total,
                    error: None,
                    models: Vec::new(),
                    custom: None,
                    custom_error: None,
                }
            }
            None if self.installed() => State::Installed,
            None if downloaded > 0 => State::Paused,
            None => State::NotInstalled,
        };
        Status {
            state,
            downloaded,
            total,
            error: inner.error.clone(),
            models: self
                .models
                .iter()
                .map(|model| self.model_status(model))
                .collect(),
            custom: self.custom_status(inner),
            custom_error: inner.custom_error.clone(),
        }
    }

    fn custom_status(&self, inner: &Inner) -> Option<CustomStatus> {
        let source = self.source()?;
        let file = self.custom_file(&source);
        let partial = partial_of(&file);
        let installed = file.is_file();
        let state = match inner
            .custom_running
            .as_ref()
            .map(|asked| asked.load(Ordering::SeqCst))
        {
            // Its files go once its thread sees the cancel.
            Some(CANCEL) => return None,
            Some(_) if inner.checking => CustomState::Checking,
            Some(RUN) => CustomState::Downloading,
            Some(_) => CustomState::Paused,
            None if installed => CustomState::Installed,
            None => CustomState::Paused,
        };
        let downloaded = if installed {
            source.size
        } else {
            fs::metadata(&partial).map_or(0, |m| m.len().min(source.size))
        };
        // Unreadable settings can't name the picked model, so the default is in
        // use.
        let in_use = installed
            && crate::read_config(&self.host)
                .is_ok_and(|loaded| loaded.config.describing_model.as_ref() == Some(&source.link));
        Some(CustomStatus {
            state,
            name: source.file_name,
            link: source.link,
            downloaded,
            total: source.size,
            sha256: source.sha256,
            path: [file, partial].into_iter().find(|path| path.is_file()),
            in_use,
        })
    }

    fn model_status(&self, model: &Model) -> ModelStatus {
        let path = [self.file(model), self.partial(model)]
            .into_iter()
            .find(|path| path.is_file());
        ModelStatus {
            name: model.name.clone(),
            size: self.on_disk(model),
            path,
        }
    }

    /// Asks for about 10% more room than is left to download, so the disk isn't
    /// filled up.
    pub fn download(self: &Arc<Self>) -> Result<Status, String> {
        let mut inner = self.inner.lock().unwrap();
        if let Some(asked) = &inner.running {
            // Paused or cancelled, but its thread hasn't noticed yet: it carries on.
            asked.store(RUN, Ordering::SeqCst);
        } else if !self.installed() {
            fs::create_dir_all(&self.folder).map_err(|e| e.to_string())?;
            let left: u64 = self
                .models
                .iter()
                .map(|model| model.size - self.on_disk(model))
                .sum();
            let needed = left + left / 10;
            let free = fs4::available_space(&self.folder).map_err(|e| e.to_string())?;
            if free < needed {
                return Err(format!(
                    "Not enough free space for the grouping models: they need {} and this disk has {} free.",
                    gigabytes(needed),
                    gigabytes(free)
                ));
            }
            let asked = Arc::new(AtomicU8::new(RUN));
            inner.running = Some(Arc::clone(&asked));
            inner.error = None;
            let models = Arc::clone(self);
            std::thread::spawn(move || models.work(&asked));
        }
        let status = self.status_of(&inner);
        drop(inner);
        self.send(&status);
        Ok(status)
    }

    pub fn pause(&self) -> Status {
        self.ask(PAUSE)
    }

    /// The picked describing model goes too.
    pub fn remove(&self) -> Result<Status, String> {
        // All under the lock, so a download can't start, or the running one end, in between.
        let mut inner = self.inner.lock().unwrap();
        inner.error = None;
        match &inner.running {
            Some(asked) => asked.store(CANCEL, Ordering::SeqCst),
            None => self.delete_files().map_err(|e| e.to_string())?,
        }
        self.remove_custom_locked(&mut inner)?;
        let status = self.status_of(&inner);
        drop(inner);
        self.send(&status);
        Ok(status)
    }

    fn ask(&self, what: u8) -> Status {
        let inner = self.inner.lock().unwrap();
        if let Some(asked) = &inner.running {
            asked.store(what, Ordering::SeqCst);
        }
        let status = self.status_of(&inner);
        drop(inner);
        self.send(&status);
        status
    }

    /// On its own thread, so the user can scan and clean meanwhile.
    fn work(&self, asked: &AtomicU8) {
        let mut last_sent = Instant::now();
        let mut progress = || {
            if last_sent.elapsed() >= STATUS_EVERY {
                last_sent = Instant::now();
                self.send(&self.status());
            }
        };
        let status = loop {
            let result = self
                .models
                .iter()
                .try_for_each(|model| self.fetch_default(model, asked, &mut progress));
            // Under the lock, so a resume can't slip in between deciding to stop and stopping.
            let mut inner = self.inner.lock().unwrap();
            match (asked.load(Ordering::SeqCst), result) {
                (RUN, Err(Stopped::Asked)) => continue,
                // However it ended, a cancel removes everything.
                (CANCEL, _) => {
                    if let Err(e) = self.delete_files() {
                        inner.error = Some(format!("Couldn't delete the downloaded files: {e}"));
                    }
                }
                (_, Err(Stopped::Failed(message) | Stopped::Refused(message))) => {
                    inner.error = Some(message)
                }
                _ => {}
            }
            inner.running = None;
            break self.status_of(&inner);
        };
        self.send(&status);
    }

    fn fetch_default(
        &self,
        model: &Model,
        asked: &AtomicU8,
        progress: &mut impl FnMut(),
    ) -> Result<(), Stopped> {
        let target = Target {
            role: &model.role,
            url: &model.url,
            size: model.size,
            file: self.file(model),
            partial: self.partial(model),
        };
        if target.file.is_file() {
            return Ok(());
        }
        if fetch(&target, asked, progress)? != model.sha256 {
            // A wrong file is never resumed: the next try starts again.
            let _ = fs::remove_file(&target.partial);
            return Err(Stopped::Failed(format!(
                "The {} downloaded damaged. Try again.",
                model.role
            )));
        }
        fs::rename(&target.partial, &target.file)
            .map_err(|e| Stopped::Failed(format!("Downloading the {} failed: {e}", model.role)))
    }

    /// `None` resumes the stopped one. At most one picked model is kept.
    pub fn download_custom(self: &Arc<Self>, link: Option<String>) -> Result<Status, String> {
        let source = match link {
            Some(link) => {
                if self.inner.lock().unwrap().custom_running.is_some() {
                    return Err("Cancel the model being downloaded first.".to_string());
                }
                let parsed = core::describing_model_link(&link)?;
                Source {
                    size: downloads::remote_size(&parsed.url)?,
                    link: link.trim().to_string(),
                    url: parsed.url,
                    file_name: parsed.file_name,
                    sha256: None,
                }
            }
            None => self
                .source()
                .ok_or("There's no model download to resume.")?,
        };
        let mut inner = self.inner.lock().unwrap();
        if let Some(asked) = &inner.custom_running {
            // Paused, but its thread hasn't noticed yet: it carries on.
            asked.store(RUN, Ordering::SeqCst);
        } else {
            let fresh = self
                .source()
                .is_none_or(|old| old.link != source.link || old.sha256.is_some());
            let partial = partial_of(&self.custom_file(&source));
            let left = match fresh {
                true => source.size,
                false => {
                    source.size - fs::metadata(&partial).map_or(0, |m| m.len().min(source.size))
                }
            };
            let needed = left + left / 10;
            let free = fs4::available_space(&self.folder).map_err(|e| e.to_string())?;
            if free < needed {
                return Err(format!(
                    "Not enough free space for {}: it needs {} and this disk has {} free.",
                    source.file_name,
                    gigabytes(needed),
                    gigabytes(free)
                ));
            }
            if fresh {
                // A new pick replaces the old one, and the default describes files meanwhile.
                self.remove_custom_locked(&mut inner)?;
                let folder = self.custom_folder();
                fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
                let json = serde_json::to_string(&source).map_err(|e| e.to_string())?;
                core::write_atomically(&folder.join(SOURCE_FILE), json.as_bytes())
                    .map_err(|e| e.to_string())?;
            }
            let asked = Arc::new(AtomicU8::new(RUN));
            inner.custom_running = Some(Arc::clone(&asked));
            inner.custom_error = None;
            let models = Arc::clone(self);
            std::thread::spawn(move || models.work_custom(&source, &asked));
        }
        let status = self.status_of(&inner);
        drop(inner);
        self.send(&status);
        Ok(status)
    }

    pub fn pause_custom(&self) -> Status {
        let inner = self.inner.lock().unwrap();
        if let Some(asked) = &inner.custom_running {
            asked.store(PAUSE, Ordering::SeqCst);
        }
        let status = self.status_of(&inner);
        drop(inner);
        self.send(&status);
        status
    }

    pub fn remove_custom(&self) -> Result<Status, String> {
        let mut inner = self.inner.lock().unwrap();
        self.remove_custom_locked(&mut inner)?;
        let status = self.status_of(&inner);
        drop(inner);
        self.send(&status);
        Ok(status)
    }

    pub fn use_custom(&self, picked: bool) -> Result<Status, String> {
        let link = match picked {
            true => Some(
                self.source()
                    .filter(|source| source.sha256.is_some())
                    .ok_or("The model you picked isn't downloaded.")?
                    .link,
            ),
            false => None,
        };
        crate::save_setting(&self.host, &SettingChange::DescribingModel(link))
            .map_err(|e| e.message)?;
        let status = self.status();
        self.send(&status);
        Ok(status)
    }

    /// The caller holds the lock, so no download starts in between.
    fn remove_custom_locked(&self, inner: &mut Inner) -> Result<(), String> {
        inner.custom_error = None;
        if let Some(asked) = &inner.custom_running {
            asked.store(CANCEL, Ordering::SeqCst);
            return Ok(());
        }
        self.use_default_if_custom()?;
        self.delete_custom().map_err(|e| e.to_string())
    }

    fn use_default_if_custom(&self) -> Result<(), String> {
        // Settings that can't be read can't name the picked model either.
        let picked = crate::read_config(&self.host)
            .is_ok_and(|loaded| loaded.config.describing_model.is_some());
        if picked {
            crate::save_setting(&self.host, &SettingChange::DescribingModel(None))
                .map_err(|e| e.message)?;
        }
        Ok(())
    }

    fn work_custom(&self, source: &Source, asked: &AtomicU8) {
        let mut last_sent = Instant::now();
        let mut progress = || {
            if last_sent.elapsed() >= STATUS_EVERY {
                last_sent = Instant::now();
                self.send(&self.status());
            }
        };
        let file = self.custom_file(source);
        let target = Target {
            role: "model you picked",
            url: &source.url,
            size: source.size,
            partial: partial_of(&file),
            file,
        };
        let status = loop {
            let result = fetch(&target, asked, &mut progress)
                .and_then(|sha256| self.accept_custom(source, &target, sha256, asked));
            // Under the lock, so a resume can't slip in between deciding to stop and stopping.
            let mut inner = self.inner.lock().unwrap();
            inner.checking = false;
            match (asked.load(Ordering::SeqCst), result) {
                (RUN, Err(Stopped::Asked)) => continue,
                (CANCEL, _) => {
                    // A cancel that came in as it was switched to goes back to the default.
                    let removed = self
                        .use_default_if_custom()
                        .and_then(|()| self.delete_custom().map_err(|e| e.to_string()));
                    if let Err(e) = removed {
                        inner.custom_error =
                            Some(format!("Couldn't delete the downloaded file: {e}"));
                    }
                }
                (_, Err(Stopped::Refused(reason))) => {
                    let _ = self.delete_custom();
                    inner.custom_error = Some(format!(
                        "{} can't be used: {reason}. It was deleted, and the default model still describes your files.",
                        source.file_name
                    ));
                }
                (_, Err(Stopped::Failed(message))) => inner.custom_error = Some(message),
                _ => {}
            }
            inner.custom_running = None;
            break self.status_of(&inner);
        };
        self.send(&status);
    }

    /// Switched to only once it has proved it can describe a file.
    fn accept_custom(
        &self,
        source: &Source,
        target: &Target,
        sha256: String,
        asked: &AtomicU8,
    ) -> Result<(), Stopped> {
        self.inner.lock().unwrap().checking = true;
        self.send(&self.status());
        grouping::check_describing_model(&target.partial).map_err(Stopped::Refused)?;
        if asked.load(Ordering::SeqCst) != RUN {
            return Err(Stopped::Asked);
        }
        let failed = |e: &dyn std::fmt::Display| {
            Stopped::Failed(format!("Couldn't switch to the model you picked: {e}"))
        };
        let checked = Source {
            sha256: Some(sha256),
            ..source.clone()
        };
        let json = serde_json::to_string(&checked).map_err(|e| failed(&e))?;
        fs::rename(&target.partial, &target.file).map_err(|e| failed(&e))?;
        core::write_atomically(&self.custom_folder().join(SOURCE_FILE), json.as_bytes())
            .map_err(|e| failed(&e))?;
        crate::save_setting(
            &self.host,
            &SettingChange::DescribingModel(Some(source.link.clone())),
        )
        .map_err(|e| failed(&e.message))?;
        Ok(())
    }

    fn source(&self) -> Option<Source> {
        let bytes = fs::read(self.custom_folder().join(SOURCE_FILE)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// Cards are stored by the model's file name, so a hash of its link keeps
    /// same-named models apart.
    fn custom_file(&self, source: &Source) -> PathBuf {
        let from: String = Sha256::digest(source.url.as_bytes())[..4]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        self.custom_folder()
            .join(format!("{from}-{}", source.file_name))
    }

    fn custom_folder(&self) -> PathBuf {
        self.folder.join(CUSTOM_FOLDER)
    }

    fn delete_custom(&self) -> io::Result<()> {
        match fs::remove_dir_all(self.custom_folder()) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    fn on_disk(&self, model: &Model) -> u64 {
        if self.file(model).is_file() {
            return model.size;
        }
        fs::metadata(self.partial(model))
            .map(|m| m.len().min(model.size))
            .unwrap_or(0)
    }

    fn file(&self, model: &Model) -> PathBuf {
        self.folder.join(&model.file_name)
    }

    fn partial(&self, model: &Model) -> PathBuf {
        self.folder.join(format!("{}.part", model.file_name))
    }

    fn delete_files(&self) -> io::Result<()> {
        for path in self
            .models
            .iter()
            .flat_map(|model| [self.file(model), self.partial(model)])
        {
            match fs::remove_file(&path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }

    fn send(&self, status: &Status) {
        (self.send)(status);
    }
}

fn fetch(
    target: &Target,
    asked: &AtomicU8,
    progress: &mut impl FnMut(),
) -> Result<String, Stopped> {
    let failed = |e: &dyn std::fmt::Display| {
        Stopped::Failed(format!("Downloading the {} failed: {e}", target.role))
    };
    let stop = || asked.load(Ordering::SeqCst) != RUN;
    match downloads::fetch(target.url, target.size, &target.partial, &stop, progress) {
        Ok(downloads::Fetched::Complete) => {}
        Ok(downloads::Fetched::Stopped) => return Err(Stopped::Asked),
        Err(reason) => return Err(failed(&reason)),
    }
    sha256(&target.partial, asked)
        .map_err(|e| failed(&e))?
        .ok_or(Stopped::Asked)
}

fn partial_of(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

fn sha256(path: &Path, asked: &AtomicU8) -> io::Result<Option<String>> {
    // A model file in the app's own data folder; no path comes from a web request.
    // nosemgrep: rust.actix.path-traversal.tainted-path.tainted-path
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        if asked.load(Ordering::SeqCst) != RUN {
            return Ok(None);
        }
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(Some(
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    ))
}

/// Decimal units, as macOS and Windows show disk space.
fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

#[cfg(test)]
mod tests {
    use std::thread;

    use files_cleaner_core::SystemTrash;

    use super::*;
    use crate::downloads::test_server::{Reply, Server};

    fn hash(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn model(server: &Server, name: &str, bytes: &[u8]) -> Model {
        Model {
            role: format!("{name} model"),
            name: name.to_string(),
            file_name: format!("{name}.gguf"),
            url: server.url(&format!("/{name}")),
            size: bytes.len() as u64,
            sha256: hash(bytes),
        }
    }

    fn grouping_models(models: [Model; 2]) -> (tempfile::TempDir, Arc<GroupingModels>) {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::new(
            dir.path().join("data"),
            dir.path().join("home"),
            // Never used: these tests trash nothing.
            Arc::new(SystemTrash),
        );
        let folder = dir.path().join("models");
        let grouping = GroupingModels::new(host, folder, models, Box::new(|_| {}));
        (dir, Arc::new(grouping))
    }

    fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
        for _ in 0..1000 {
            if done() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out waiting until {what}");
    }

    fn reading() -> Vec<u8> {
        (0..64 * 1024).map(|i| (i % 251) as u8).collect()
    }

    const COMPARISON: &[u8] = b"comparison model bytes";

    #[test]
    fn both_models_download_and_are_then_installed() {
        let bytes = reading();
        let server = Server::start(vec![
            ("/reading", Reply::file(&bytes)),
            ("/comparison", Reply::file(COMPARISON)),
        ]);
        let (_dir, models) = grouping_models([
            model(&server, "reading", &bytes),
            model(&server, "comparison", COMPARISON),
        ]);
        assert_eq!(models.status().state, State::NotInstalled);

        models.download().unwrap();
        wait_until("installed", || models.status().state == State::Installed);

        let (reading_file, comparison_file) = models.files(None).unwrap();
        assert_eq!(fs::read(reading_file).unwrap(), bytes);
        assert_eq!(fs::read(comparison_file).unwrap(), COMPARISON);
        assert!(models.status().models.iter().all(|m| m
            .path
            .as_ref()
            .is_some_and(|path| path.extension().unwrap() == "gguf")));
    }

    #[test]
    fn a_paused_download_keeps_its_part_and_resumes_from_it() {
        let bytes = reading();
        let paced = Reply::File {
            bytes: bytes.clone(),
            ranges: true,
            pace: Some(Duration::from_millis(5)),
            cut_first_after: None,
        };
        let server = Server::start(vec![
            ("/reading", paced),
            ("/comparison", Reply::file(COMPARISON)),
        ]);
        let (_dir, models) = grouping_models([
            model(&server, "reading", &bytes),
            model(&server, "comparison", COMPARISON),
        ]);

        models.download().unwrap();
        wait_until("some has come", || models.status().downloaded > 0);
        assert_eq!(models.pause().state, State::Paused);
        // Settled once the part stops growing, so the resume makes a new request.
        let mut kept = 0;
        wait_until("the part stops growing", || {
            thread::sleep(Duration::from_millis(50));
            let now = models.status().downloaded;
            let settled = now == kept;
            kept = now;
            settled
        });
        assert!(kept > 0 && kept < bytes.len() as u64);

        models.download().unwrap();
        wait_until("installed", || models.status().state == State::Installed);

        assert!(server.requests().contains(&format!("GET /reading {kept}")));
        assert_eq!(fs::read(models.files(None).unwrap().0).unwrap(), bytes);
    }

    #[test]
    fn a_damaged_download_is_deleted_and_reported() {
        let server = Server::start(vec![
            ("/reading", Reply::file(b"not what was pinned")),
            ("/comparison", Reply::file(COMPARISON)),
        ]);
        let mut reading_model = model(&server, "reading", b"not what was pinned");
        reading_model.sha256 = hash(b"the pinned file");
        let (dir, models) =
            grouping_models([reading_model, model(&server, "comparison", COMPARISON)]);

        models.download().unwrap();
        wait_until("it has failed", || models.status().error.is_some());

        let status = models.status();
        assert!(status.error.unwrap().contains("damaged"));
        assert_eq!(status.state, State::NotInstalled);
        assert!(!dir.path().join("models").join("reading.gguf.part").exists());
    }

    #[test]
    fn a_dropped_download_keeps_its_part_and_says_so_then_resumes() {
        let bytes = reading();
        let dropped = Reply::File {
            bytes: bytes.clone(),
            ranges: true,
            pace: None,
            cut_first_after: Some(1000),
        };
        let server = Server::start(vec![
            ("/reading", dropped),
            ("/comparison", Reply::file(COMPARISON)),
        ]);
        let (_dir, models) = grouping_models([
            model(&server, "reading", &bytes),
            model(&server, "comparison", COMPARISON),
        ]);

        models.download().unwrap();
        wait_until("it has failed", || models.status().error.is_some());
        let failed = models.status();
        assert_eq!(failed.state, State::Paused);
        assert_eq!(failed.downloaded, 1000);

        models.download().unwrap();
        wait_until("installed", || models.status().state == State::Installed);
        assert!(server.requests().contains(&"GET /reading 1000".to_string()));
    }

    #[test]
    fn removing_deletes_the_installed_models() {
        let server = Server::start(vec![
            ("/reading", Reply::file(b"reading")),
            ("/comparison", Reply::file(COMPARISON)),
        ]);
        let (dir, models) = grouping_models([
            model(&server, "reading", b"reading"),
            model(&server, "comparison", COMPARISON),
        ]);
        models.download().unwrap();
        wait_until("installed", || models.status().state == State::Installed);

        assert_eq!(models.remove().unwrap().state, State::NotInstalled);

        assert_eq!(fs::read_dir(dir.path().join("models")).unwrap().count(), 0);
    }

    /// As a download stopped in an earlier launch leaves it: the link is a
    /// Hugging Face one, but the file comes from the test server.
    fn stopped_custom_download(models: &GroupingModels, url: String, size: u64, part: &[u8]) {
        let source = Source {
            link: "https://huggingface.co/someone/model/blob/main/picked.gguf".to_string(),
            url,
            file_name: "picked.gguf".to_string(),
            size,
            sha256: None,
        };
        fs::create_dir_all(models.custom_folder()).unwrap();
        fs::write(
            models.custom_folder().join(SOURCE_FILE),
            serde_json::to_string(&source).unwrap(),
        )
        .unwrap();
        fs::write(partial_of(&models.custom_file(&source)), part).unwrap();
    }

    #[test]
    fn a_picked_model_that_cant_describe_a_file_is_resumed_then_refused_and_deleted() {
        let picked = b"GGUF but not really a model".to_vec();
        let server = Server::start(vec![("/picked", Reply::file(&picked))]);
        let (_dir, models) = grouping_models([
            model(&server, "reading", b"reading"),
            model(&server, "comparison", COMPARISON),
        ]);
        stopped_custom_download(
            &models,
            server.url("/picked"),
            picked.len() as u64,
            &picked[..4],
        );

        models.download_custom(None).unwrap();
        wait_until("it is refused", || models.status().custom_error.is_some());

        let status = models.status();
        assert!(status.custom_error.unwrap().contains("can't be used"));
        assert!(status.custom.is_none());
        assert!(!models.custom_folder().exists());
        assert_eq!(server.requests(), ["GET /picked 4"]);
        let settings = crate::read_config(&models.host).unwrap().config;
        assert_eq!(settings.describing_model, None);
    }

    #[test]
    fn cancelling_a_picked_models_download_deletes_it() {
        let picked = reading();
        let paced = Reply::File {
            bytes: picked.clone(),
            ranges: true,
            pace: Some(Duration::from_millis(5)),
            cut_first_after: None,
        };
        let server = Server::start(vec![("/picked", paced)]);
        let (_dir, models) = grouping_models([
            model(&server, "reading", b"reading"),
            model(&server, "comparison", COMPARISON),
        ]);
        stopped_custom_download(&models, server.url("/picked"), picked.len() as u64, b"");

        models.download_custom(None).unwrap();
        wait_until("some has come", || {
            models.status().custom.is_some_and(|c| c.downloaded > 0)
        });
        models.remove_custom().unwrap();

        wait_until("its folder is gone", || !models.custom_folder().exists());
        assert!(models.status().custom.is_none());
    }
}
