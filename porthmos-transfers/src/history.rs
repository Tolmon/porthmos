//! What the transfer history keeps about a finished row. The host stores the entries.

use chrono::{DateTime, Utc};
use porthmos_i18n as i18n;
use porthmos_vfs::VfsPath;
use serde::{Deserialize, Serialize};

use crate::{
    Direction, JobStatus, TransferJob,
    rows::{QueueRow, RowState},
};

pub const MAX_FAILED_FILES: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryResult {
    Done,
    PartlyFailed { failed: usize },
    Failed,
    Cancelled,
    Interrupted,
}

impl HistoryResult {
    pub fn text(&self) -> String {
        let key = match self {
            HistoryResult::Done => "history.result.done",
            HistoryResult::PartlyFailed { .. } => "history.result.partly_failed",
            HistoryResult::Failed => "history.result.failed",
            HistoryResult::Cancelled => "history.result.cancelled",
            HistoryResult::Interrupted => "history.result.interrupted",
        };
        i18n::text(key)
    }

    pub fn detailed_text(&self) -> String {
        match self {
            HistoryResult::PartlyFailed { failed } => {
                i18n::text_with("history.result.partly_failed_count", &[("failed", &failed.to_string())])
            }
            other => other.text(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub finished_at: DateTime<Utc>,
    pub connection: String,
    pub direction: Direction,
    pub label: String,
    pub local_path: String,
    pub remote_path: String,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes: u64,
    pub result: HistoryResult,
    #[serde(default)]
    pub failed_count: usize,
    #[serde(default)]
    pub failed_files: Vec<String>,
}

/// An entry with no files yet: a scan that failed, or the start of a row's entry.
pub fn empty_entry(
    finished_at: DateTime<Utc>, connection: String, direction: Direction, label: String, result: HistoryResult,
) -> HistoryEntry {
    HistoryEntry {
        finished_at,
        connection,
        direction,
        label,
        local_path: String::new(),
        remote_path: String::new(),
        files_done: 0,
        files_total: 0,
        bytes: 0,
        result,
        failed_count: 0,
        failed_files: Vec::new(),
    }
}

fn common_directory<'a>(paths: impl Iterator<Item = &'a VfsPath>) -> VfsPath {
    let mut common: Option<VfsPath> = None;
    for path in paths {
        let parent = path.parent().unwrap_or_else(|| path.clone());
        common = Some(match common {
            None => parent,
            Some(current) if current.is_absolute() != parent.is_absolute() => VfsPath::default(),
            Some(current) => VfsPath::from_segments(
                current.is_absolute(),
                current
                    .segments()
                    .zip(parent.segments())
                    .take_while(|(left, right)| left == right)
                    .map(|(segment, _)| segment),
            ),
        });
    }
    common.unwrap_or_default()
}

fn history_result(state: RowState) -> HistoryResult {
    match state {
        RowState::Done => HistoryResult::Done,
        RowState::PartlyFailed(failed) => HistoryResult::PartlyFailed { failed },
        RowState::Failed => HistoryResult::Failed,
        RowState::Cancelled => HistoryResult::Cancelled,
        RowState::Scanning | RowState::AwaitingAnswer | RowState::Running | RowState::Queued | RowState::Paused => {
            HistoryResult::Interrupted
        }
    }
}

/// The entry for a row, counting only the given jobs of it.
pub fn entry_for_jobs(
    finished_at: DateTime<Utc>, connection: String, row: &QueueRow, jobs: &[&TransferJob],
) -> HistoryEntry {
    let (local_path, remote_path) = match jobs {
        [job] if job.display_name == row.label => (job.local_path.clone(), job.remote_path.clone()),
        _ => {
            let remote_paths: Vec<VfsPath> = jobs.iter().map(|job| VfsPath::new(&job.remote_path)).collect();
            (
                common_directory(jobs.iter().map(|job| &job.local_path)),
                common_directory(remote_paths.iter()).to_string_lossy().into_owned(),
            )
        }
    };
    let failed: Vec<&&TransferJob> = jobs.iter().filter(|job| matches!(job.status, JobStatus::Failed(_))).collect();
    HistoryEntry {
        local_path: local_path.to_string_lossy().into_owned(),
        remote_path,
        files_done: jobs.iter().filter(|job| job.status == JobStatus::Completed).count(),
        files_total: jobs.len(),
        bytes: jobs
            .iter()
            .map(|job| if job.status == JobStatus::Completed { job.total_bytes } else { job.transferred_bytes })
            .sum(),
        failed_count: failed.len(),
        failed_files: failed.iter().take(MAX_FAILED_FILES).map(|job| job.display_name.clone()).collect(),
        ..empty_entry(finished_at, connection, row.direction, row.label.clone(), history_result(row.state))
    }
}
