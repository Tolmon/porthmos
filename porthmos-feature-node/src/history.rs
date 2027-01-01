//! A server's figures over a stretch of time: one `metrics` question and page for each `porthmos-node bridge`, until
//! the Node has no more.

use std::collections::BTreeMap;

use porthmos_api::metrics::{self, ContainerState, Sample};
use porthmos_api::{MAX_MESSAGE_BYTES, Message, decode};
use porthmos_exec::{Command, Exec};
use porthmos_ops::Subject;
use serde_json::Value;

use crate::probe::{bridge, greeting, run};

/// The most pages asked for one range, and containers kept, whatever the Node sends.
const MAX_PAGES: usize = 24;
const MAX_CONTAINERS: usize = metrics::MAX_SAMPLE_CONTAINERS;
const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Range {
    Hour,
    #[default]
    Day,
    Week,
    Year,
}

impl Range {
    pub const ALL: [Range; 4] = [Range::Hour, Range::Day, Range::Week, Range::Year];

    /// In milliseconds.
    pub fn length(self) -> u64 {
        match self {
            Range::Hour => HOUR,
            Range::Day => DAY,
            Range::Week => 7 * DAY,
            Range::Year => 365 * DAY,
        }
    }

    /// The stretch one point covers: a few hundred points at most, as many as a chart can show.
    pub fn step(self) -> u64 {
        match self {
            Range::Hour => MINUTE,
            Range::Day => 10 * MINUTE,
            Range::Week => HOUR,
            Range::Year => 2 * DAY,
        }
    }
}

/// The server over one stretch. A figure that could not be read is `None`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Point {
    /// When it began, in milliseconds since the Unix epoch, by the server's clock.
    pub at: u64,
    pub cpu_percent: Option<f32>,
    pub memory_used: Option<u64>,
    pub memory_total: Option<u64>,
    /// Bytes a second, of all interfaces but Docker's own, which would count container traffic twice.
    pub received: Option<u64>,
    pub sent: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Usage {
    pub at: u64,
    /// Thousandths of one CPU.
    pub cpu_millicores: Option<u32>,
    pub memory_bytes: Option<u64>,
    /// Bytes a second over all of its networks. A Node from before it recorded them sends neither.
    pub received: Option<u64>,
    pub sent: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Figures {
    /// The stretch asked for, by the server's clock.
    pub from: u64,
    pub to: u64,
    /// Oldest first.
    pub points: Vec<Point>,
    /// By the name Docker gives, which is the server's text.
    pub containers: BTreeMap<String, Vec<Usage>>,
    /// The Node or this page left something out.
    pub partial: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum History {
    Read(Figures),
    /// The Node refused; only its code.
    Refused(String),
    /// Nothing that can be read came back.
    NoAnswer,
}

pub async fn history(exec: &dyn Exec, range: Range) -> History {
    ask(exec, range).await.unwrap_or(History::NoAnswer)
}

async fn text(exec: &dyn Exec, command: Command) -> Option<String> {
    let output = run(exec, command, &[]).await?;
    Some(String::from_utf8(output.stdout).ok()?.trim_end_matches('\n').to_string())
}

async fn ask(exec: &dyn Exec, range: Range) -> Option<History> {
    let account = text(exec, Command::new("id").arg("-un")).await?;
    // The server's clock, so that a desktop with another one does not look at the wrong stretch.
    let seconds: u64 = text(exec, Command::new("date").arg("+%s")).await?.parse().ok()?;
    let to = seconds.checked_mul(1000)?;
    let from = to.saturating_sub(range.length());
    let mut figures = Figures { from, to, ..Figures::default() };
    let mut next = from;
    for _ in 0..MAX_PAGES {
        let question = metrics::Message::Metrics {
            subject: Subject::user(account.as_str()),
            from: next,
            to,
            step: Some(range.step()),
        };
        let mut input = greeting()?;
        input.extend(metrics::encode(&question).ok()?);
        input.push(b'\n');
        let output = run(exec, bridge(), &input).await?;
        let answer = output.stdout.split(|byte| *byte == b'\n').nth(1)?;
        if answer.len() > MAX_MESSAGE_BYTES {
            return None;
        }
        // `decode` holds the counts and names to their bounds, and the samples to rising order.
        let Ok(metrics::Message::MetricsPage { samples, next: more }) = metrics::decode(answer) else {
            return match decode(answer) {
                Ok(Message::Refused { code, .. }) => Some(History::Refused(code)),
                _ => None,
            };
        };
        // shortcut: the pinned porthmos-api drops the container rates, so they are read from the JSON beside it;
        // read them from `ContainerState` once the pin reaches 0.18.0.
        let raw: Value = serde_json::from_slice(answer).ok()?;
        for (index, sample) in samples.into_iter().enumerate() {
            // A stretch is named by its start, which can be before `from`.
            let earliest = from.saturating_sub(range.step());
            if sample.at >= earliest && sample.at <= to && figures.points.last().is_none_or(|last| sample.at > last.at)
            {
                add(&mut figures, sample, &raw["samples"][index]["containers"]);
            }
        }
        match more {
            None => return Some(History::Read(figures)),
            // A cursor that does not move would ask for the same page again.
            Some(more) if more > next => next = more,
            Some(_) => break,
        }
    }
    figures.partial = true;
    Some(History::Read(figures))
}

/// `raw` is the sample's container list as sent, in the same order.
fn add(figures: &mut Figures, sample: Sample, raw: &Value) {
    let interfaces = sample.interfaces.iter().filter(|i| !i.name.starts_with("docker") && !i.name.starts_with("br-"));
    let sum = |rates: &mut dyn Iterator<Item = u64>| rates.reduce(u64::saturating_add);
    let memory = sample.memory.as_ref().filter(|memory| memory.total > 0);
    figures.partial |= sample.truncated;
    figures.points.push(Point {
        at: sample.at,
        cpu_percent: sample.cpu_percent.filter(|cpu| cpu.is_finite()).map(|cpu| cpu.clamp(0.0, 100.0)),
        memory_used: memory.map(|memory| memory.total.saturating_sub(memory.available)),
        memory_total: memory.map(|memory| memory.total),
        received: sum(&mut interfaces.clone().filter_map(|i| i.rx_per_second)),
        sent: sum(&mut interfaces.clone().filter_map(|i| i.tx_per_second)),
    });
    let containers = sample.containers.into_iter().flatten().enumerate();
    for (index, ContainerState { name, cpu_millicores, memory_bytes, .. }) in containers {
        if figures.containers.len() == MAX_CONTAINERS && !figures.containers.contains_key(&name) {
            figures.partial = true;
            continue;
        }
        let rate = |field: &str| raw[index][field].as_u64();
        let (received, sent) = (rate("rx_per_second"), rate("tx_per_second"));
        let usage = Usage { at: sample.at, cpu_millicores, memory_bytes, received, sent };
        figures.containers.entry(name).or_default().push(usage);
    }
}

#[cfg(test)]
mod tests;
