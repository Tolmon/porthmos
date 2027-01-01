//! A server's health as its Node last read it: a `discovery` and a `processes` question through `porthmos-node
//! bridge`, put together as the snapshot the desktop's own probe makes. Anything the probe would show and the Node
//! did not give means no snapshot at all, and the server is asked itself.

use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

use porthmos_api::discovery::{self, Report};
use porthmos_api::{MAX_MESSAGE_BYTES, processes};
use porthmos_exec::{Command, Exec};
use porthmos_monitor::{Cpu, Disk, Host, Interface, Load, Memory, Process, Snapshot, hides_or_reorders_text};
use porthmos_ops::Subject;

use crate::probe::{Node, Part, bridge, greeting, read, run};

/// The Node reads every five seconds: an older reading than this, by the server's clock, is not shown as current.
const MAX_AGE_SECONDS: u64 = 20;
/// The account, its uid and the time, then any mount the Node's module cannot see and `df` here can: one of the
/// account's FUSE mounts, or a disk under a temporary folder, of which the module has its own.
const WHO: &str = "id -un && id -u && date +%s && awk '$2 !~ /^\\/(proc|sys|dev|run)(\\/|$)/ && \
                   ($3 ~ /^fuse/ || ($3 != \"tmpfs\" && $2 ~ /^\\/(var\\/)?tmp(\\/|$)/))' /proc/mounts";
/// The problems of a report that leave something out of a snapshot.
const NEEDED: [&str; 7] = ["host", "cpu", "load", "memory", "disks", "network", "interfaces"];

/// A snapshot and how old it is, once read.
type Reading = Pin<Box<dyn Future<Output = Option<(Snapshot, Duration)>> + Send>>;

/// The snapshot and how old it is, or `None` when no Node gave a whole, recent and unaltered one.
pub fn health(exec: Arc<dyn Exec>) -> Reading {
    Box::pin(async move { ask(exec.as_ref()).await })
}

async fn ask(exec: &dyn Exec) -> Option<(Snapshot, Duration)> {
    // The Node only answers a question that claims the account it sees on its socket.
    let who = run(exec, Command::shell(WHO), &[]).await?;
    let who = String::from_utf8(who.stdout).ok()?;
    let mut lines = who.lines();
    let (account, uid, now) = (lines.next()?, lines.next()?, lines.next()?);
    if lines.next().is_some() {
        return None;
    }
    let (uid, now): (u32, u64) = (uid.parse().ok()?, now.parse().ok()?);
    let subject = || Subject::user(account);

    let question = discovery::Message::Discovery { subject: subject() };
    let answer = answered(exec, discovery::encode(&question).ok()?).await?;
    let Ok(discovery::Message::DiscoveryReport { report: Some(report) }) = discovery::decode(answer.first()?) else {
        return None;
    };
    let question = processes::Message::Processes { subject: subject() };
    let pages = answered(exec, processes::encode(&question).ok()?).await?;
    let (processes, read_at) = listed(&pages, uid)?;

    let age = now.saturating_sub(report.at.min(read_at) / 1000);
    if age > MAX_AGE_SECONDS {
        return None;
    }
    Some((snapshot(*report, processes, uid)?, Duration::from_secs(age)))
}

/// The lines the Node answers `question` with, after its `hello`.
async fn answered(exec: &dyn Exec, question: Vec<u8>) -> Option<Vec<Vec<u8>>> {
    let mut input = greeting()?;
    input.extend(question);
    input.push(b'\n');
    let output = run(exec, bridge(), &input).await?;
    if !matches!(read(&output), Node::Ready { missing, .. } if !missing.contains(&Part::Discovery)) {
        return None;
    }
    let lines = output.stdout.split(|byte| *byte == b'\n').skip(1).filter(|line| !line.is_empty());
    lines.map(|line| (line.len() <= MAX_MESSAGE_BYTES).then(|| line.to_vec())).collect()
}

/// The whole list and when it was read. A viewer is refused it, and an old Node does not know the question.
fn listed(pages: &[Vec<u8>], uid: u32) -> Option<(Vec<Process>, u64)> {
    let mut found = Vec::new();
    let mut read_at = None;
    for (index, line) in pages.iter().enumerate() {
        let Ok(processes::Message::ProcessesPage { at, uid: theirs, processes, more, truncated, problem }) =
            processes::decode(line)
        else {
            return None;
        };
        let last = index + 1 == pages.len();
        if theirs != uid || truncated || problem.is_some() || more == last || *read_at.get_or_insert(at) != at {
            return None;
        }
        // The probe over SSH shows what was removed.
        if processes.iter().any(|process| process.redacted) || found.len() + processes.len() > processes::MAX_PROCESSES
        {
            return None;
        }
        found.extend(processes.into_iter().map(|process| Process {
            pid: process.pid,
            uid: process.uid,
            user: process.user.map(|user| shown(&user)),
            name: shown(&process.name),
            command: shown(&process.command),
            cpu_percent: process.cpu_percent,
            memory_percent: process.memory_percent,
            nice: process.nice,
        }));
    }
    // Without a percentage on any, it is the Node's first reading.
    found.iter().any(|process| process.cpu_percent.is_some()).then_some((found, read_at?))
}

/// The API refuses control characters; the probe's parser drops these too.
fn shown(text: &str) -> String {
    text.chars().filter(|character| !hides_or_reorders_text(*character)).collect()
}

fn snapshot(report: Report, processes: Vec<Process>, uid: u32) -> Option<Snapshot> {
    if report.truncated || report.problems.iter().any(|problem| NEEDED.contains(&problem.as_str())) {
        return None;
    }
    let (host, cpu) = (report.host?, report.cpu?);
    cpu.percent?;
    let mut interfaces: Vec<Interface> = report
        .interfaces
        .into_iter()
        .map(|interface| Interface {
            name: shown(&interface.name),
            rx_per_second: interface.rx_per_second,
            tx_per_second: interface.tx_per_second,
        })
        .collect();
    interfaces.sort_by(|left, right| (left.name == "lo", &left.name).cmp(&(right.name == "lo", &right.name)));
    Some(Snapshot {
        host: Host {
            hostname: host.hostname.map(|text| shown(&text)),
            os: host.os.map(|text| shown(&text)),
            kernel: host.kernel.map(|text| shown(&text)),
            uptime_seconds: host.uptime_seconds,
        },
        cpu: Cpu { cores: cpu.cores, percent: cpu.percent },
        load: report.load.map(|load| Load { one: load.one, five: load.five, fifteen: load.fifteen }),
        memory: Some(report.memory?).map(|memory| Memory {
            total: memory.total,
            available: memory.available,
            swap_total: memory.swap_total,
            swap_free: memory.swap_free,
        }),
        disks: report
            .disks
            .into_iter()
            .map(|disk| Disk {
                mount: shown(&disk.mount),
                device: shown(&disk.device),
                total: disk.total,
                used: disk.used,
            })
            .collect(),
        interfaces,
        processes,
        uid,
        problems: Vec::new(),
    })
}

#[cfg(test)]
mod tests;
