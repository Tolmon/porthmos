//! The apps a server's Node deploys: one `apps` question and page for each `porthmos-node bridge`, until the last.
//! Read only. The messages are read here: the pinned `porthmos-api` does not hold them yet. Of an app's environment
//! only names are read, so an answer that carries values is no answer.

use porthmos_api::{MAX_MESSAGE_BYTES, Message, decode};
use porthmos_exec::{Command, Exec};
use porthmos_ops::Subject;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::probe::{Node, bridge, greeting, read, run};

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
    ask(exec).await.unwrap_or(Apps::Node(Node::Unreachable))
}

/// `None` when a command did not run or did not end in time.
async fn ask(exec: &dyn Exec) -> Option<Apps> {
    let subject = match account(exec).await? {
        Ok(subject) => subject,
        Err(failed) => return Some(failed),
    };
    let (mut entries, mut after) = (Vec::new(), Value::Null);
    for _ in 0..MAX_PAGES {
        let mut question = json!({ "type": "apps", "subject": &subject });
        if !after.is_null() {
            question["after"] = after;
        }
        let answer = match answer(exec, CAPABILITY, question.to_string().into_bytes()).await? {
            Ok(answer) => answer,
            Err(failed) => return Some(failed),
        };
        let Some((page, next)) = page(&answer) else {
            return Some(Apps::NoAnswer);
        };
        entries.extend(page);
        if next.is_null() {
            return Some(Apps::Read { entries, truncated: false });
        }
        after = next;
    }
    Some(Apps::Read { entries, truncated: true })
}

/// Who a question claims to be: the Node only answers for the account it sees on its socket.
pub(crate) async fn account(exec: &dyn Exec) -> Option<Result<Subject, Apps>> {
    let account = run(exec, Command::new("id").arg("-un"), &[]).await?;
    let Ok(account) = String::from_utf8(account.stdout) else {
        return Some(Err(Apps::NoAnswer));
    };
    Some(Ok(Subject::user(account.trim_end_matches('\n'))))
}

/// The line a Node that advertises `capability` answers `question` with, or why there is none (never `Apps::Read`).
pub(crate) async fn answer(exec: &dyn Exec, capability: &str, question: Vec<u8>) -> Option<Result<Vec<u8>, Apps>> {
    let mut input = greeting()?;
    input.extend(question);
    input.push(b'\n');
    let output = run(exec, bridge(), &input).await?;
    match read(&output) {
        Node::Ready { .. } => {}
        node => return Some(Err(Apps::Node(node))),
    }
    let mut lines = output.stdout.split(|byte| *byte == b'\n');
    let hello = lines.next().and_then(|line| decode(line).ok());
    if !matches!(hello, Some(Message::Hello(hello)) if hello.capabilities.iter().any(|one| one == capability)) {
        return Some(Err(Apps::NotOffered));
    }
    let Some(answer) = lines.next().filter(|line| line.len() <= MAX_MESSAGE_BYTES) else {
        return Some(Err(Apps::NoAnswer));
    };
    if let Ok(Message::Refused { code, .. }) = decode(answer) {
        return Some(Err(Apps::Refused(code)));
    }
    Some(Ok(answer.to_vec()))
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
