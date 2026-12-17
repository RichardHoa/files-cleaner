use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::journal::{self, lock_sessions, Journals, SessionError};
use crate::planner::{names_below, OperationKind, Reason};
use crate::session_journal::{OperationState, SessionJournal};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub id: String,
    pub scan_root: PathBuf,
    /// Milliseconds since the Unix epoch.
    pub started_at: i64,
    pub status: SessionStatus,
    /// Whether or not undone since.
    pub done: usize,
    pub restored: usize,
    /// Excludes those found gone by an earlier Undo.
    pub left_to_undo: usize,
    pub total_size: u64,
    pub kind_counts: BTreeMap<OperationKind, usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPage {
    /// Unreadable Journals count too, as only the requested page's are read.
    pub total: usize,
    pub sessions: Vec<SessionInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionStatus {
    Completed,
    Crashed,
    Undone,
    PartlyUndone,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDetails {
    pub info: SessionInfo,
    pub operations: Vec<SessionOperation>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionOperation {
    pub id: String,
    pub kind: OperationKind,
    pub source: PathBuf,
    pub destination: Option<PathBuf>,
    /// False for an older Session's Trash, which went to a folder in its Scan
    /// Root.
    pub in_system_trash: bool,
    pub relative_path: Vec<String>,
    pub size: u64,
    pub state: OperationState,
    /// `None` for a Session recorded before Reasons were journaled.
    pub reason: Option<Reason>,
    /// Not a Reason, which says why the Plan proposed it.
    pub note: Option<String>,
    /// For a Duplicate whose copy was kept.
    pub kept_copy: Option<KeptCopy>,
}

/// Where a Duplicate's kept copy is now: the Reason has its path from when the
/// Plan was made, and it is the Filed Copy, which a Session may have moved since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum KeptCopy {
    At { path: PathBuf },
    InTrash,
    Unknown,
}

impl SessionOperation {
    /// `None` while it's in the System Trash, which is the OS's to show, or
    /// once it's gone.
    pub fn where_now(&self) -> Option<&Path> {
        match self.state {
            OperationState::Done if !self.in_system_trash => self.destination.as_deref(),
            OperationState::Done | OperationState::Unrecoverable => None,
            _ => Some(&self.source),
        }
    }
}

fn session_info(session: &SessionJournal) -> SessionInfo {
    let carried_out = session.operations.iter().filter(|op| {
        matches!(
            op.state,
            OperationState::Done | OperationState::Undone | OperationState::Unrecoverable
        )
    });
    let mut done = 0;
    let mut total_size = 0;
    let mut kind_counts = BTreeMap::new();
    for op in carried_out {
        done += 1;
        total_size += op.planned.size;
        *kind_counts.entry(op.kind).or_insert(0) += 1;
    }
    let in_state = |state| {
        session
            .operations
            .iter()
            .filter(|op| op.state == state)
            .count()
    };
    let restored = in_state(OperationState::Undone);
    let left_to_undo = in_state(OperationState::Done);
    let status = if restored > 0 && restored == done {
        SessionStatus::Undone
    } else if restored > 0 {
        SessionStatus::PartlyUndone
    } else if session.finished {
        SessionStatus::Completed
    } else {
        SessionStatus::Crashed
    };
    SessionInfo {
        id: session.header.id.clone(),
        scan_root: session.header.scan_root.clone(),
        started_at: session.header.started_at,
        status,
        done,
        restored,
        left_to_undo,
        total_size,
        kind_counts,
    }
}

/// IDs sort by start time, so only the page's Journals are read. An unreadable
/// one is left out rather than hiding the others, so its page is one short.
pub fn list_sessions(
    journal_dir: &Path,
    offset: usize,
    limit: usize,
) -> Result<SessionPage, SessionError> {
    if !journal_dir.exists() {
        return Ok(SessionPage {
            total: 0,
            sessions: Vec::new(),
        });
    }
    let journals = Journals::open(journal_dir)?;
    let mut ids = journals.session_ids()?;
    ids.sort_unstable_by(|a, b| b.cmp(a));
    let mut sessions = Vec::new();
    for id in ids.iter().skip(offset).take(limit) {
        match SessionJournal::read(&journals, id) {
            Ok(session) => sessions.push(session_info(&session)),
            Err(SessionError::BadJournal { .. }) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(SessionPage {
        total: ids.len(),
        sessions,
    })
}

pub fn session_details(
    session_id: &str,
    journal_dir: &Path,
) -> Result<SessionDetails, SessionError> {
    let journals = Journals::open(journal_dir)?;
    let session = SessionJournal::read(&journals, session_id)?;
    let root = &session.header.scan_root;
    let mut done = None;
    let mut operations = Vec::new();
    for op in &session.operations {
        let kept_copy = match &op.reason {
            Some(Reason::Duplicate { kept: Some(kept) }) => {
                let path = kept.iter().fold(root.clone(), |path, name| path.join(name));
                if path.exists() {
                    Some(KeptCopy::At { path })
                } else {
                    if done.is_none() {
                        done = Some(done_operations(&journals)?);
                    }
                    Some(follow(path, done.as_deref().unwrap_or_default()))
                }
            }
            _ => None,
        };
        operations.push(SessionOperation {
            id: op.id.clone(),
            kind: op.kind,
            source: op.source.clone(),
            destination: op.destination.clone(),
            in_system_trash: op.in_system_trash,
            relative_path: names_below(root, &op.source),
            size: op.planned.size,
            state: op.state,
            reason: op.reason.clone(),
            note: op.note.clone(),
            kept_copy,
        });
    }
    Ok(SessionDetails {
        info: session_info(&session),
        operations,
    })
}

struct DoneOperation {
    source: PathBuf,
    destination: Option<PathBuf>,
    in_system_trash: bool,
}

/// Every Session's, oldest first. An unreadable Journal is left out, as in
/// `list_sessions`.
fn done_operations(journals: &Journals) -> Result<Vec<DoneOperation>, SessionError> {
    let mut ids = journals.session_ids()?;
    ids.sort_unstable();
    let mut done = Vec::new();
    for id in ids {
        let session = match SessionJournal::read(journals, &id) {
            Ok(session) => session,
            Err(SessionError::BadJournal { .. }) => continue,
            Err(e) => return Err(e),
        };
        done.extend(
            session
                .operations
                .into_iter()
                .filter(|op| {
                    op.state == OperationState::Done && op.kind != OperationKind::CreateFolder
                })
                .map(|op| DoneOperation {
                    source: op.source,
                    destination: op.destination,
                    in_system_trash: op.in_system_trash,
                }),
        );
    }
    Ok(done)
}

/// At each hop the latest Operation from that path wins, since an older one may
/// have moved a different file that was there before.
fn follow(mut path: PathBuf, done: &[DoneOperation]) -> KeptCopy {
    let mut used = vec![false; done.len()];
    loop {
        if path.exists() {
            return KeptCopy::At { path };
        }
        let Some(at) = (0..done.len())
            .rev()
            .find(|&i| !used[i] && done[i].source == path)
        else {
            return KeptCopy::Unknown;
        };
        used[at] = true;
        match (&done[at].destination, done[at].in_system_trash) {
            (_, true) => return KeptCopy::InTrash,
            (Some(destination), false) => path = destination.clone(),
            (None, false) => return KeptCopy::Unknown,
        }
    }
}

/// Journals only: no Scan Root or Trash is touched.
pub fn delete_all_sessions(journal_dir: &Path) -> Result<usize, SessionError> {
    let _lock = lock_sessions(journal_dir)?;
    Ok(journal::remove_all_sessions(journal_dir)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn operation(state: OperationState, in_system_trash: bool) -> SessionOperation {
        SessionOperation {
            id: "op".into(),
            kind: OperationKind::Move,
            source: PathBuf::from("/root/a.txt"),
            destination: Some(PathBuf::from("/root/Notes/a.txt")),
            in_system_trash,
            relative_path: vec!["a.txt".into()],
            size: 1,
            state,
            reason: None,
            note: None,
            kept_copy: None,
        }
    }

    #[test]
    fn where_now_is_the_destination_when_done_nothing_in_the_trash_and_the_source_otherwise() {
        let source = Some(Path::new("/root/a.txt"));
        let destination = Some(Path::new("/root/Notes/a.txt"));
        let rows = [
            (OperationState::Done, false, destination),
            (OperationState::Done, true, None),
            (OperationState::Unrecoverable, false, None),
            (OperationState::Unrecoverable, true, None),
            (OperationState::Undone, true, source),
            (OperationState::Skipped, false, source),
            (OperationState::Failed, false, source),
            (OperationState::Started, false, source),
        ];
        for (state, in_system_trash, expected) in rows {
            let op = operation(state, in_system_trash);
            assert_eq!(
                op.where_now(),
                expected,
                "{state:?}, in the System Trash: {in_system_trash}"
            );
        }
    }
}
