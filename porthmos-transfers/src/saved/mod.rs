//! The unfinished-transfers file format. Reading it from disk is left to the caller.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{Direction, JobStatus, TransferQueue};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedJob {
    pub connection: String,
    pub direction: Direction,
    pub local_path: String,
    pub remote_path: String,
    pub display_name: String,
    pub total_bytes: u64,
    #[serde(default)]
    pub transferred_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<u64>,
    #[serde(default)]
    pub remove_source: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedMove {
    pub batch: u64,
    pub connection: String,
    pub direction: Direction,
    pub roots: Vec<String>,
}

#[derive(Deserialize)]
pub struct SavedFile {
    #[serde(default)]
    pub jobs: Vec<SavedJob>,
    #[serde(default)]
    pub moves: Vec<SavedMove>,
}

#[derive(Serialize)]
struct SavedFileRef<'a> {
    jobs: &'a [SavedJob],
    moves: &'a [SavedMove],
}

pub fn unfinished(queue: &TransferQueue, connection_of: impl Fn(u64) -> String) -> Vec<SavedJob> {
    queue
        .jobs()
        .filter(|job| matches!(job.status, JobStatus::Queued | JobStatus::InProgress | JobStatus::Failed(_)))
        .map(|job| SavedJob {
            connection: connection_of(job.session_id),
            direction: job.direction,
            local_path: job.local_path.to_string_lossy().into_owned(),
            remote_path: job.remote_path.clone(),
            display_name: job.display_name.clone(),
            total_bytes: job.total_bytes,
            transferred_bytes: job.transferred_bytes,
            modified: job.modified,
            remove_source: job.remove_source,
            batch: job.batch_id,
            label: job.batch_id.and_then(|batch| queue.batch_label(batch)).map(str::to_string),
            failure: match &job.status {
                JobStatus::Failed(message) => Some(message.to_string()),
                _ => None,
            },
        })
        .collect()
}

pub fn render(jobs: &[SavedJob]) -> Result<String> {
    render_with_moves(jobs, &[])
}

pub fn render_with_moves(jobs: &[SavedJob], moves: &[SavedMove]) -> Result<String> {
    Ok(toml::to_string(&SavedFileRef { jobs, moves })?)
}

#[cfg(test)]
mod tests;
