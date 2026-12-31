//! What a check found, and the score that follows from it. The words are the desktop's.

/// The four things the score is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Ports,
    Ssh,
    Certificates,
    Backups,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Low,
    Medium,
    High,
    Critical,
}

impl Severity {
    /// The points a finding of this severity takes off.
    pub const fn points(self) -> u8 {
        match self {
            Self::Low => 5,
            Self::Medium => 10,
            Self::High => 25,
            Self::Critical => 40,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// A service that should not face a network listens on an address other than loopback.
    Port {
        port: u16,
        service: &'static str,
        udp: bool,
    },
    RootLogin,
    PasswordLogin,
    EmptyPasswords,
    /// Keyboard-interactive is on, which with PAM asks for the password although password login is off.
    KeyboardPassword,
    ManyAuthTries(u32),
    /// The old algorithms sshd offers.
    WeakAlgorithms(Vec<String>),
    /// Certificate files that have expired.
    Expired(Vec<String>),
    /// Certificate files that expire within 30 days.
    Expiring(Vec<String>),
    /// Every place looked at was read, and none schedules a restic or borg backup.
    NoBackupJob,
}

/// The program a scheduled backup job runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Restic,
    Borg,
    Borgmatic,
    Resticprofile,
    Autorestic,
    Emborg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Schedule {
    SystemTimer,
    UserTimer,
    SystemCron,
    UserCron,
}

/// A scheduled backup job. Nothing else about it is collected: its command line can hold a password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Job {
    pub tool: Tool,
    pub schedule: Schedule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub severity: Severity,
    pub problem: Problem,
}

/// How much of an area was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Checked,
    /// Something could not be read: no findings does not mean no problems.
    Partial(Reason),
    Unknown(Reason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The server did not answer this part in a form that could be read.
    Unreadable,
    /// The list of listening sockets was cut off or could not be opened.
    Sockets,
    /// `sshd -T` needs root and `sudo -n` was refused.
    SshNeedsRoot,
    /// The server has no `openssl`.
    NoOpenssl,
    /// Some certificate files or folders could not be read.
    CertificatesUnreadable,
    /// No certificate in the places looked at; there may be others.
    NoCertificates,
    /// Without root, other users' crontabs and timers are hidden.
    BackupsNeedRoot,
    /// Some crontabs, timers or scripts could not be read.
    BackupsUnreadable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AreaReport {
    pub area: Area,
    pub state: State,
    pub findings: Vec<Finding>,
    /// How many items were read (certificates).
    pub read: usize,
    /// The scheduled backup jobs found.
    pub jobs: Vec<Job>,
}

impl AreaReport {
    pub(crate) fn unknown(area: Area, reason: Reason) -> Self {
        Self { area, state: State::Unknown(reason), findings: Vec::new(), read: 0, jobs: Vec::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub areas: [AreaReport; 4],
}

impl Report {
    /// How many areas were read in full.
    pub fn checked(&self) -> usize {
        self.areas.iter().filter(|area| area.state == State::Checked).count()
    }

    /// 100 less the points of every finding, never below 0. `None` when nothing was read in full and nothing was
    /// found, so that an unread server has no score. An unread part takes no points and gives none.
    pub fn score(&self) -> Option<u8> {
        let findings = || self.areas.iter().flat_map(|area| &area.findings);
        if self.checked() == 0 && findings().next().is_none() {
            return None;
        }
        Some(findings().fold(100, |left: u8, finding| left.saturating_sub(finding.severity.points())))
    }
}
