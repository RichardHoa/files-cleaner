//! For tuning the grouping. Holds file contents, so the app turns it on in
//! debug builds only.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

use crate::cluster::{centroid, cosine};
use crate::{file_name, Analysis, Settings};

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

pub fn trace_to(folder: impl Into<PathBuf>) {
    let _ = FOLDER.set(folder.into());
}

/// So each analysis's traces stand alone.
pub fn clear_trace() {
    if let Some(folder) = FOLDER.get() {
        let _ = fs::remove_dir_all(folder);
    }
}

/// Lets callers skip building the text.
pub(crate) fn enabled() -> bool {
    FOLDER.get().is_some()
}

pub(crate) const CARDS: &str = "cards";
pub(crate) const PLACING: &str = "placing";
pub(crate) const SIMILARITY: &str = "similarity";
pub(crate) const TIMINGS: &str = "timings";

fn path(kind: &str, name: &str) -> Option<PathBuf> {
    let folder = FOLDER.get()?.join(kind);
    fs::create_dir_all(&folder).ok()?;
    let name: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':') {
                '_'
            } else {
                c
            }
        })
        .collect();
    Some(folder.join(name))
}

/// Only for tuning, so failures are ignored.
pub(crate) fn write(kind: &str, name: &str, text: &str) {
    if let Some(path) = path(kind, name) {
        let _ = fs::write(path, text);
    }
}

pub(crate) fn time(text: &str) {
    use std::io::Write;
    if let Some(path) = path(TIMINGS, "timings.log") {
        let _ = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut f| f.write_all(text.as_bytes()));
    }
}

pub(crate) fn secs(d: std::time::Duration) -> String {
    format!("{:.2} s", d.as_secs_f64())
}

/// For tuning the thresholds: compares what clustering compares.
pub(crate) fn similarity_report(
    analysis: &Analysis,
    settings: &Settings,
    folders: &[(String, &[usize])],
    ungrouped: &[usize],
    placed: &BTreeMap<usize, String>,
    similarity: impl Fn(usize, usize) -> f32,
) -> String {
    const NEAREST: usize = 10;
    let n = analysis.files.len();
    let mut home: Vec<Option<&str>> = vec![None; n];
    for (name, members) in folders {
        members.iter().for_each(|&i| home[i] = Some(name));
    }
    let label = |i: usize| {
        format!(
            "{}  [topic: {}]",
            file_name(&analysis.files[i]),
            analysis.cards[i].topic
        )
    };
    let average = |i: usize, members: &[usize]| {
        let others: Vec<f32> = members
            .iter()
            .filter(|&&j| j != i)
            .map(|&j| similarity(i, j))
            .collect();
        others.iter().sum::<f32>() / others.len().max(1) as f32
    };
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Folder threshold {:.2} · existing folder threshold {:.2} · smallest folder {}\n\
         Same topic, or topics sharing a mark, count as 1.00. Folders of archives, images, installers and scanned PDFs aren't listed.\n",
        settings.folder_threshold, settings.existing_folder_threshold, settings.smallest_folder
    );
    for (name, members) in folders {
        let inside =
            members.iter().map(|&i| average(i, members)).sum::<f32>() / members.len() as f32;
        let _ = writeln!(
            out,
            "== {name} ({} files), average inside {inside:.2}",
            members.len()
        );
        for &i in members.iter() {
            let _ = writeln!(out, "   in   {:.2}  {}", average(i, members), label(i));
        }
        let mut outside: Vec<(f32, usize)> = (0..n)
            .filter(|i| !members.contains(i))
            .map(|i| (average(i, members), i))
            .collect();
        outside.sort_by(|a, b| b.0.total_cmp(&a.0));
        for &(score, i) in outside.iter().take(NEAREST) {
            let place = home[i].map_or("left where it is".to_string(), |f| format!("in {f}"));
            let _ = writeln!(out, "   out  {score:.2}  {}  ({place})", label(i));
        }
        let centre = centroid(members.iter().map(|&i| &analysis.vectors[i])).unwrap_or_default();
        for f in &analysis.subfolders {
            let _ = writeln!(
                out,
                "   existing {:.2}  {}/",
                cosine(&centre, &f.centroid),
                f.name
            );
        }
        out.push('\n');
    }
    let _ = writeln!(out, "== Left out of every folder");
    for &i in ungrouped {
        let nearest_file = (0..n)
            .filter(|&j| j != i)
            .map(|j| (similarity(i, j), j))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let nearest_folder = folders
            .iter()
            .map(|(name, members)| (average(i, members), name))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let _ = write!(out, "   {}", label(i));
        if let Some((score, name)) = nearest_folder {
            let _ = write!(out, "\n        nearest folder {score:.2} {name}");
        }
        if let Some((score, j)) = nearest_file {
            let _ = write!(
                out,
                "\n        nearest file   {score:.2} {}",
                file_name(&analysis.files[j])
            );
        }
        if let Some(folder) = placed.get(&i) {
            let _ = write!(out, "\n        placed by the model in {folder}");
        }
        out.push('\n');
    }
    out
}
