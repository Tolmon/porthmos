use porthmos_monitor::{PortsSection, PortsSnapshot, SocketProtocol};

use super::section;
use crate::{Area, AreaReport, Finding, Problem, Reason, Severity, State};

/// The monitor reads this many sockets of one kind at most; a list this long may be cut.
const CUT: usize = porthmos_monitor::MAX_SOCKETS;

/// Services that should not face a network: they have no or weak protection by default, or send passwords in
/// clear text. SSH and web ports are expected to be open and are not here.
const RISKY: [(u16, bool, &str, Severity); 21] = [
    (21, false, "FTP", Severity::Medium),
    (23, false, "Telnet", Severity::High),
    (111, false, "rpcbind", Severity::Medium),
    (161, true, "SNMP", Severity::Medium),
    (445, false, "SMB", Severity::High),
    (512, false, "rexec", Severity::High),
    (513, false, "rlogin", Severity::High),
    (514, false, "rsh", Severity::High),
    (2049, false, "NFS", Severity::Medium),
    (2375, false, "Docker API without TLS", Severity::Critical),
    (2379, false, "etcd", Severity::High),
    (3306, false, "MySQL", Severity::High),
    (3389, false, "RDP", Severity::High),
    (5432, false, "PostgreSQL", Severity::High),
    (5900, false, "VNC", Severity::High),
    (6379, false, "Redis", Severity::High),
    (9200, false, "Elasticsearch", Severity::High),
    (10255, false, "kubelet read-only API", Severity::High),
    (11211, false, "memcached", Severity::High),
    (11211, true, "memcached", Severity::High),
    (27017, false, "MongoDB", Severity::High),
];

fn exposed(local: &str) -> Option<u16> {
    let (address, port) = local.rsplit_once(':')?;
    if address.starts_with("127.") || address == "[::1]" {
        return None;
    }
    port.parse().ok()
}

fn readable(snapshot: Option<&PortsSnapshot>) -> Option<&PortsSnapshot> {
    snapshot.filter(|s| !s.problems.contains(&PortsSection::Sockets))
}

/// How much of the listening sockets was read.
pub(super) fn state(snapshot: Option<&PortsSnapshot>, answer: &str) -> State {
    let Some(snapshot) = readable(snapshot) else {
        return State::Unknown(Reason::Sockets);
    };
    let whole = section(answer, "ports").is_some_and(|lines| lines.is_empty()) && snapshot.listening.len() < CUT;
    if whole { State::Checked } else { State::Partial(Reason::Sockets) }
}

pub(super) fn read(snapshot: Option<&PortsSnapshot>, answer: &str) -> AreaReport {
    let Some(snapshot) = readable(snapshot) else {
        return AreaReport::unknown(Area::Ports, Reason::Sockets);
    };
    let mut findings = Vec::new();
    for (port, udp, service, severity) in RISKY {
        let protocol = if udp { SocketProtocol::Udp } else { SocketProtocol::Tcp };
        if snapshot.listening.iter().any(|s| s.protocol == protocol && exposed(&s.local) == Some(port)) {
            findings.push(Finding { severity, problem: Problem::Port { port, service, udp } });
        }
    }
    let state = state(Some(snapshot), answer);
    AreaReport { area: Area::Ports, state, findings, read: snapshot.listening.len(), jobs: Vec::new() }
}
