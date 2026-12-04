use std::fs;
use std::io;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::atomic_file::write_atomically;

/// Each save rewrites the whole file, so two saves of different sections at
/// once would otherwise lose one of them.
static SAVING: Mutex<()> = Mutex::new(());

/// Before the settings shared one file. The models offer is no longer asked,
/// so its answer goes with them.
const OLD_FILES: [(&str, Option<&str>); 5] = [
    ("config.json", Some("config")),
    ("recent-scan-roots.json", Some("recentScanRoots")),
    ("onboarding.json", Some("onboarding")),
    ("reading-pace.json", Some("readingPace")),
    ("grouping-models-offer.json", None),
];

pub(crate) fn saving() -> MutexGuard<'static, ()> {
    SAVING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Missing reads as empty. A file that isn't a JSON object is an error, so a
/// save never replaces settings the user can still fix or reset.
pub(crate) fn read_object(path: &Path) -> io::Result<Map<String, Value>> {
    // The app's own settings file; no path comes from a web request.
    // nosemgrep: rust.actix.path-traversal.tainted-path.tainted-path
    let bytes = match fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        result => result?,
    };
    match serde_json::from_slice(&bytes) {
        Ok(Value::Object(object)) => Ok(object),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{} isn't valid; reset the settings to fix it",
                path.display()
            ),
        )),
    }
}

pub(crate) fn write_object(path: &Path, object: &Map<String, Value>) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut text = serde_json::to_string_pretty(object).expect("JSON values always serialise");
    text.push('\n');
    write_atomically(path, text.as_bytes())
}

/// `None` when the file or the section is missing or doesn't parse, so one bad
/// section never stands in the way of the others.
pub fn read_section<T: DeserializeOwned>(path: &Path, key: &str) -> Option<T> {
    serde_json::from_value(read_object(path).ok()?.remove(key)?).ok()
}

pub fn save_section(path: &Path, key: &str, value: impl Serialize) -> io::Result<()> {
    let value = serde_json::to_value(value).map_err(io::Error::other)?;
    update_section(path, key, |_: Option<Value>| Some(value))
}

/// `None` from `change` removes the section. A section that doesn't parse is
/// given to `change` as `None`.
pub(crate) fn update_section<T: DeserializeOwned + Serialize>(
    path: &Path,
    key: &str,
    change: impl FnOnce(Option<T>) -> Option<T>,
) -> io::Result<()> {
    let _saving = saving();
    let mut object = read_object(path)?;
    let current = object
        .remove(key)
        .and_then(|value| serde_json::from_value(value).ok());
    if let Some(value) = change(current) {
        object.insert(
            key.into(),
            serde_json::to_value(value).map_err(io::Error::other)?,
        );
    }
    write_object(path, &object)
}

/// Safe to run on every launch: an old file is deleted only once its contents
/// are saved, and one that can't be read stays where it is.
pub fn move_old_settings(settings: &Path) -> io::Result<()> {
    let Some(folder) = settings.parent() else {
        return Ok(());
    };
    let _saving = saving();
    // Left alone until it is fixed or reset, as it can't be added to.
    let Ok(mut object) = read_object(settings) else {
        return Ok(());
    };
    let mut moved = Vec::new();
    for (name, key) in OLD_FILES {
        let old = folder.join(name);
        let Ok(bytes) = fs::read(&old) else {
            continue;
        };
        if let Some(key) = key.filter(|key| !object.contains_key(*key)) {
            let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            object.insert(key.into(), value);
        }
        moved.push(old);
    }
    if moved.is_empty() {
        return Ok(());
    }
    write_object(settings, &object)?;
    for old in moved {
        fs::remove_file(old)?;
    }
    Ok(())
}
