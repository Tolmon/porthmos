//! Scheduled restic and borg jobs, from `backups.sh`.
//!
//! What is looked at: `/etc/crontab`, `/etc/anacrontab`, `/etc/cron.d`, `/etc/cron.{hourly,daily,weekly,monthly}`,
//! user crontabs, enabled systemd timers (system, every user's and those enabled for all users), and one level of
//! the scripts those run. Not seen: schedulers inside containers or daemons, transient timers, other tools, backups
//! made from outside, and commands whose tool or subcommand is in a variable.
//!
//! The score: a job found neither adds nor takes points, because a schedule is no proof that a backup works. No job,
//! with every place read, takes [`Severity::Medium`] points: medium, not high, because the server cannot show
//! backups made from outside. Anything unread with no job found is unknown and takes nothing.
//!
//! Job command lines can hold repository passwords. The script prints only fixed words, and only those are read
//! here, so nothing the server says is carried into the report.

use super::section;
use crate::{Area, AreaReport, Finding, Job, Problem, Reason, Schedule, Severity, State, Tool};

fn tool(word: &str) -> Option<Tool> {
    Some(match word {
        "restic" => Tool::Restic,
        "borg" => Tool::Borg,
        "borgmatic" => Tool::Borgmatic,
        "resticprofile" => Tool::Resticprofile,
        "autorestic" => Tool::Autorestic,
        "emborg" => Tool::Emborg,
        _ => return None,
    })
}

fn schedule(word: &str) -> Option<Schedule> {
    Some(match word {
        "system-timer" => Schedule::SystemTimer,
        "user-timer" => Schedule::UserTimer,
        "system-cron" => Schedule::SystemCron,
        "user-cron" => Schedule::UserCron,
        _ => return None,
    })
}

pub(super) fn read(answer: &str) -> AreaReport {
    let unknown = |reason| AreaReport::unknown(Area::Backups, reason);
    let Some(lines) = section(answer, "backups") else {
        return unknown(Reason::Unreadable);
    };
    // Without its last word the script stopped early, and "none found" would be a guess.
    let Some((&"done", lines)) = lines.split_last() else {
        return unknown(Reason::Unreadable);
    };
    let (mut jobs, mut unread) = (Vec::new(), None);
    for line in lines {
        let job = line
            .strip_prefix("job\t")
            .and_then(|rest| rest.split_once('\t'))
            .and_then(|(name, kind)| Some(Job { tool: tool(name)?, schedule: schedule(kind)? }));
        match job {
            Some(job) if !jobs.contains(&job) => jobs.push(job),
            Some(_) => {}
            None if *line == "unread\troot" => unread = Some(Reason::BackupsNeedRoot),
            None => unread = unread.or(Some(Reason::BackupsUnreadable)),
        }
    }
    let mut findings = Vec::new();
    let state = match unread {
        None => {
            if jobs.is_empty() {
                findings.push(Finding { severity: Severity::Medium, problem: Problem::NoBackupJob });
            }
            State::Checked
        }
        Some(reason) if jobs.is_empty() => State::Unknown(reason),
        Some(reason) => State::Partial(reason),
    };
    AreaReport { area: Area::Backups, state, findings, read: jobs.len(), jobs }
}
