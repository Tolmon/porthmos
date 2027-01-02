//! The apps a server's Node deploys: one `apps` question and page for each `porthmos-node bridge`, until the last.
//! Read only. The messages are read here: the pinned `porthmos-api` does not hold them yet. Of an app's environment
//! only names are read, so an answer that carries values is no answer.

use porthmos_client::{Failure, Page, account};
use porthmos_exec::Exec;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::probe::{Node, client};

/// What a Node advertises when it answers `apps`.
const CAPABILITY: &str = "apps";
/// The most entries in one page, as the Node sends them.
const MAX_PER_PAGE: usize = 64;
/// The most pages asked for; what is past them is said to be left out.
const MAX_PAGES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Apps {
    /// By project, each project's own entry before its apps. `truncated`: some were not asked for.
    Read { entries: Vec<AppEntry>, truncated: bool },
    /// The Node does not answer `apps`: it needs an update.
    NotOffered,
    /// No Node that could be asked.
    Node(Node),
    /// The Node refused the question; only its code.
    Refused(String),
    /// Nothing that can be read came back.
    NoAnswer,
}

/// Every text here is the server's: cut it before it is shown.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "entry", rename_all = "snake_case")]
pub enum AppEntry {
    Project(AppProject),
    App(App),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct AppProject {
    pub project: String,
    pub environment: String,
    /// The id of the plan that waits for approval.
    pub plan: Option<String>,
    pub error: Option<String>,
    /// `applying`, `applied` or `failed`.
    pub approved: Option<String>,
    pub approved_error: Option<String>,
    pub not_applied: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct App {
    pub project: String,
    pub name: String,
    /// `pending`, `pulling`, `applied`, `failed` or `removing`; `None` for one that is only in the pending plan.
    pub state: Option<String>,
    pub code: Option<String>,
    pub running: Option<String>,
    pub digest: Option<String>,
    pub spec: Option<AppSpec>,
    pub pending: Option<AppChange>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct AppSpec {
    pub image: String,
    pub ports: Vec<AppPort>,
    /// Names only.
    pub env: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct AppPort {
    /// On the server's loopback address.
    pub host: u16,
    pub container: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AppChange {
    /// `added`, `changed` or `removed`.
    pub change: String,
    #[serde(default)]
    pub spec: Option<AppSpec>,
}

pub async fn apps(exec: &dyn Exec) -> Apps {
    ask(exec).await.unwrap_or_else(Apps::from)
}

async fn ask(exec: &dyn Exec) -> Result<Apps, Failure> {
    let subject = account(exec).await?;
    let mut entries = Vec::new();
    let question = |after: Option<Value>| {
        let mut question = json!({ "type": "apps", "subject": &subject });
        if let Some(after) = after {
            question["after"] = after;
        }
        Some(question.to_string().into_bytes())
    };
    let read = |answer: &[u8]| {
        let (found, next) = page(answer)?;
        entries.extend(found);
        Some(if next.is_null() { Page::Last } else { Page::More(next) })
    };
    let whole = client(exec).pages(Some(CAPABILITY), MAX_PAGES, question, read).await?;
    Ok(Apps::Read { entries, truncated: !whole })
}

impl From<Failure> for Apps {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Node(why) => Apps::Node(why.into()),
            Failure::NotOffered => Apps::NotOffered,
            Failure::Refused(code) => Apps::Refused(code),
            Failure::NoAnswer => Apps::NoAnswer,
        }
    }
}

/// The entries of an `apps_page` and its `next`, which is `null` on the last.
fn page(answer: &[u8]) -> Option<(Vec<AppEntry>, Value)> {
    let mut answer: Value = serde_json::from_slice(answer).ok()?;
    if answer["type"] != "apps_page" {
        return None;
    }
    let entries: Vec<AppEntry> = serde_json::from_value(answer["entries"].take()).ok()?;
    (entries.len() <= MAX_PER_PAGE).then(|| (entries, answer["next"].take()))
}

#[cfg(test)]
mod tests;
