use super::section;
use crate::{Area, AreaReport, Certificate, Expiry, Finding, Part, Problem, Reason, Severity, State};

pub(super) fn list(answer: &str) -> Part<Certificate> {
    let unknown = |reason| Part { state: State::Unknown(reason), items: Vec::new() };
    let Some(lines) = section(answer, "certificates") else {
        return unknown(Reason::Unreadable);
    };
    if lines.contains(&"no-openssl") {
        return unknown(Reason::NoOpenssl);
    }
    let (mut items, mut unread) = (Vec::new(), false);
    for line in lines {
        let found = line.split_once('\t').and_then(|(word, path)| {
            let expiry = match word {
                "ok" => Expiry::Valid,
                "soon" => Expiry::Soon,
                "expired" => Expiry::Expired,
                _ => return None,
            };
            Some(Certificate { path: path.to_string(), expiry })
        });
        match found {
            Some(found) => items.push(found),
            // `unread`, and anything this does not understand.
            None => unread = true,
        }
    }
    let state = match (items.is_empty(), unread) {
        (true, true) => State::Unknown(Reason::CertificatesUnreadable),
        (true, false) => State::Unknown(Reason::NoCertificates),
        (false, true) => State::Partial(Reason::CertificatesUnreadable),
        (false, false) => State::Checked,
    };
    Part { state, items }
}

pub(super) fn read(answer: &str) -> AreaReport {
    let Part { state, items } = list(answer);
    let paths = |expiry| items.iter().filter(|one| one.expiry == expiry).map(|one| one.path.clone()).collect();
    let (expired, soon): (Vec<String>, Vec<String>) = (paths(Expiry::Expired), paths(Expiry::Soon));
    let mut findings = Vec::new();
    if !expired.is_empty() {
        findings.push(Finding { severity: Severity::High, problem: Problem::Expired(expired) });
    }
    if !soon.is_empty() {
        findings.push(Finding { severity: Severity::Medium, problem: Problem::Expiring(soon) });
    }
    AreaReport { area: Area::Certificates, state, findings, read: items.len(), jobs: Vec::new() }
}
