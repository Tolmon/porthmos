use super::section;
use crate::{Area, AreaReport, Finding, Problem, Reason, Severity, State};

pub(super) fn read(answer: &str) -> AreaReport {
    let unknown = |reason| AreaReport::unknown(Area::Certificates, reason);
    let Some(lines) = section(answer, "certificates") else {
        return unknown(Reason::Unreadable);
    };
    if lines.contains(&"no-openssl") {
        return unknown(Reason::NoOpenssl);
    }
    let (mut expired, mut soon, mut read, mut unread) = (Vec::new(), Vec::new(), 0, false);
    for line in lines {
        match line.split_once('\t') {
            Some(("ok", _)) => read += 1,
            Some(("soon", path)) => {
                read += 1;
                soon.push(path.to_string());
            }
            Some(("expired", path)) => {
                read += 1;
                expired.push(path.to_string());
            }
            // `unread`, and anything this does not understand.
            _ => unread = true,
        }
    }
    let mut findings = Vec::new();
    if !expired.is_empty() {
        findings.push(Finding { severity: Severity::High, problem: Problem::Expired(expired) });
    }
    if !soon.is_empty() {
        findings.push(Finding { severity: Severity::Medium, problem: Problem::Expiring(soon) });
    }
    let state = match (read, unread) {
        (0, true) => State::Unknown(Reason::CertificatesUnreadable),
        (0, false) => State::Unknown(Reason::NoCertificates),
        (_, true) => State::Partial(Reason::CertificatesUnreadable),
        (_, false) => State::Checked,
    };
    AreaReport { area: Area::Certificates, state, findings, read, jobs: Vec::new() }
}
