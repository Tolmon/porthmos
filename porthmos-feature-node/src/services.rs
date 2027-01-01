//! A server's services as its Node last read them: one `discovery` question through `porthmos-node bridge`, written
//! out as the listing the desktop's own services parser reads, so that both sources pass the same checks.

use std::{fmt::Write as _, future::Future, pin::Pin, sync::Arc};

use porthmos_api::MAX_MESSAGE_BYTES;
use porthmos_api::discovery::{self, Report};
use porthmos_exec::{Command, Exec};
use porthmos_ops::Subject;

use crate::probe::{Node, Part, bridge, greeting, read, run};

/// The Node reads every few seconds: a reading older than this, by the server's clock, is a Node that stopped.
const MAX_AGE_SECONDS: u64 = 60;

/// The listing under `token`, or `None` when no Node gave a whole and recent one and the server is to be asked itself.
pub fn services(exec: Arc<dyn Exec>, token: String) -> Pin<Box<dyn Future<Output = Option<String>> + Send>> {
    Box::pin(async move { ask(exec.as_ref(), &token).await })
}

async fn ask(exec: &dyn Exec, token: &str) -> Option<String> {
    // The Node only answers a question that claims the account it sees on its socket.
    let who = run(exec, Command::shell("id -un && id -u && date +%s"), &[]).await?;
    let who = String::from_utf8(who.stdout).ok()?;
    let mut lines = who.lines();
    let (account, uid, now) = (lines.next()?, lines.next()?, lines.next()?);
    let (uid, now): (u32, u64) = (uid.parse().ok()?, now.parse().ok()?);
    let question = discovery::Message::Discovery { subject: Subject::user(account) };
    let mut input = greeting()?;
    input.extend(discovery::encode(&question).ok()?);
    input.push(b'\n');
    let output = run(exec, bridge(), &input).await?;
    if !matches!(read(&output), Node::Ready { missing, .. } if !missing.contains(&Part::Discovery)) {
        return None;
    }
    // The Node's `hello` comes first.
    let answer = output.stdout.split(|byte| *byte == b'\n').nth(1)?;
    if answer.len() > MAX_MESSAGE_BYTES {
        return None;
    }
    let Ok(discovery::Message::DiscoveryReport { report: Some(report) }) = discovery::decode(answer) else {
        return None;
    };
    (now.saturating_sub(report.at / 1000) <= MAX_AGE_SECONDS).then(|| listing(&report, uid, token))?
}

fn listing(report: &Report, uid: u32, token: &str) -> Option<String> {
    // A cut report may lack services, and the list must be whole.
    let services = report.services.as_ref().filter(|services| !report.truncated && !services.is_empty())?;
    let mut units = String::new();
    let mut files = String::new();
    for service in services {
        let words = [&service.name, &service.load, &service.active, &service.sub];
        // A field that is not one word would shift the ones after it.
        if words.into_iter().chain(&service.boot).any(|word| word.is_empty() || word.contains(char::is_whitespace)) {
            return None;
        }
        let [name, load, active, sub] = words;
        writeln!(units, "{name} {load} {active} {sub} {}", service.description).ok()?;
        if let Some(boot) = &service.boot {
            writeln!(files, "{name} {boot}").ok()?;
        }
    }
    Some(format!(
        "@@{token}:os\nLinux\n@@{token}:uid\n{uid}\n@@{token}:systemd\nyes\n\
         @@{token}:units\n{units}@@{token}:files\n{files}@@{token}:end\n"
    ))
}

#[cfg(test)]
mod tests;
