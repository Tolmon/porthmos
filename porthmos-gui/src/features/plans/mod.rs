//! The desktop half of plans: choose a blueprint, read its exact commands, approve, watch and undo.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use iced::Task;
use porthmos_core::i18n::label as tr;
use porthmos_core::{AuditRecord, AuditStatus, Command, Envelope, i18n};
use porthmos_feature_plans::{
    BUILT_IN, Blueprint, ID as PLANS_ID, MAX_BYTES, Part, PlanCommand, PlanState, Step, cluster, manifest::Draft,
};

use super::labels::{Id, Label, labels};
use super::{Enter, FeatureAction, FeatureId, FeatureView, ModalContent, Page, RailEntry, RailGroup, Shell};
use crate::icons::Icon;
use crate::theme::Palette;

pub mod history;
pub mod manifest;
pub mod view;

const SHOW: &str = "show_plans";
const DEFAULT_WAVE: &str = "10";

/// The built-in blueprints this page offers, parsed once. A test holds that only `ssh-ca` is left out: it needs
/// files that only the Certificates page writes.
static BUNDLED: LazyLock<Vec<Blueprint>> = LazyLock::new(|| {
    BUILT_IN
        .iter()
        .filter_map(|text| Blueprint::parse(&text.replace("\r\n", "\n")).ok())
        .filter(|blueprint| blueprint.name() != "ssh-ca")
        .collect()
});

#[derive(Debug, Clone)]
pub enum Message {
    Connection(String),
    /// One of the blueprints that come with Porthmos, by its place in the list.
    Bundled(usize),
    Browse,
    /// Whether this connection joins the new cluster as an agent.
    Agent(String, bool),
    /// Where the agents reach the cluster's server.
    Address(String),
    /// Show the plan of a new cluster.
    Cluster,
    /// Go and connect to a server.
    Connections,
    /// The text of the chosen file; `None` when the dialog was closed.
    Loaded(Option<Result<Box<Blueprint>, String>>),
    /// The person read every check and allows them to run.
    Check,
    Approve,
    Stop,
    /// Show what undoing would run; nothing runs yet.
    AskRevert,
    ApproveRevert,
    CancelRevert,
    /// Leave this plan and go back to the choice.
    Close,
    Toggle(usize),
    /// Whether this connection also gets the blueprint on screen.
    More(String, bool),
    /// Tick every other connected server, or none.
    AllServers(bool),
    /// Tick the connected servers of a group or tag.
    Pick(Id),
    /// How many servers a wave of a rollout takes, as typed.
    Wave(String),
    /// Whether a rollout waits for the person after each wave.
    Pause(bool),
    /// Let the next wave of a paused rollout start.
    Continue,
    /// Show or hide what one server of a rollout said.
    ToggleServer(usize),
    /// Show or hide the audit entries of one plan of the history.
    Entries(usize),
    Manifest(manifest::Message),
}

/// A blueprint or a cluster on screen and, once its checks were approved, the run it belongs to.
pub struct Chosen {
    pub(crate) parts: Vec<Part>,
    /// The steps of all parts, in the order they run, and the part each belongs to.
    pub(crate) steps: Vec<Step>,
    pub(crate) part_of: Vec<usize>,
    pub(crate) state: Option<PlanState>,
    run: Option<u64>,
    pub(crate) reverting: bool,
    pub(crate) stopping: bool,
    /// Steps whose commands and output the person opened.
    pub(crate) open: BTreeSet<usize>,
    /// The connections ticked to get the blueprint too.
    pub(crate) more: BTreeSet<String>,
    pub(crate) wave: String,
    pub(crate) pause: bool,
    /// The wave size of a rollout, once its checks were asked for: the servers are then fixed.
    pub(crate) rollout: Option<usize>,
    pub(crate) open_servers: BTreeSet<usize>,
}

impl Chosen {
    fn new(parts: Vec<Part>) -> Self {
        let steps = parts.iter().flat_map(|part| part.blueprint.steps().to_vec()).collect();
        let part_of = parts.iter().enumerate().flat_map(|(at, part)| vec![at; part.blueprint.steps().len()]).collect();
        Chosen {
            parts,
            steps,
            part_of,
            state: None,
            run: None,
            reverting: false,
            stopping: false,
            open: BTreeSet::new(),
            more: BTreeSet::new(),
            wave: DEFAULT_WAVE.into(),
            pause: false,
            rollout: None,
            open_servers: BTreeSet::new(),
        }
    }

    pub(crate) fn wave_size(&self) -> Option<usize> {
        self.wave.trim().parse().ok().filter(|size| *size > 0)
    }

    /// The ticked servers besides the one the blueprint was chosen for.
    pub(crate) fn others(&self) -> Vec<&String> {
        self.more.iter().filter(|name| name.as_str() != self.server()).collect()
    }

    /// Fixes the servers of a rollout before its checks; `false` when the wave size is not a number.
    fn spread(&mut self) -> bool {
        if self.state.is_some() || self.others().is_empty() {
            return true;
        }
        let Some(size) = self.wave_size() else {
            return false;
        };
        let first = self.parts[0].clone();
        let others = self.others().into_iter().map(|name| Part { connection: name.clone(), ..first.clone() });
        let parts = std::iter::once(first.clone()).chain(others).collect();
        let (more, pause) = (std::mem::take(&mut self.more), self.pause);
        *self = Chosen { rollout: Some(size), more, pause, ..Chosen::new(parts) };
        true
    }

    /// The only server, or the cluster's.
    pub(crate) fn server(&self) -> &str {
        &self.parts[0].connection
    }

    pub(crate) fn is_cluster(&self) -> bool {
        self.rollout.is_none() && self.parts.len() > 1
    }
}

#[derive(Default)]
pub struct Plans {
    pub(crate) connections: Vec<String>,
    /// Their groups and tags.
    pub(crate) labels: Vec<Label>,
    pub(crate) connection: Option<String>,
    pub(crate) chosen: Option<Chosen>,
    /// The connections ticked as agents of a new cluster.
    pub(crate) agents: BTreeSet<String>,
    pub(crate) address: String,
    pub(crate) problem: Option<String>,
    pub(crate) history: history::History,
    pub(crate) manifest: manifest::Repository,
    runs: u64,
}

impl Plans {
    fn choose(&mut self, shell: &Shell<'_, Box<Draft>>, blueprint: Box<Blueprint>) {
        self.read(shell);
        let Some(connection) = self.connection.clone() else {
            return;
        };
        self.problem = None;
        self.chosen = Some(Chosen::new(vec![Part { connection, blueprint, takes_token: false }]));
    }

    /// Shows the plan of a built-in blueprint for `connection`, as if both were chosen on the page. A plan that
    /// is running stays on screen instead.
    pub(crate) fn open_built_in(
        &mut self, shell: &mut Shell<'_, Box<Draft>>, connection: String, name: &str,
    ) -> Task<Message> {
        if !self.busy() {
            self.read(shell);
            self.connection = Some(connection);
            if let Some(blueprint) = BUNDLED.iter().find(|blueprint| blueprint.name() == name) {
                self.choose(shell, Box::new(blueprint.clone()));
            }
        }
        self.run_action(shell, SHOW)
    }

    /// The ticked agents that are still connected and are not the server, in the order of the list.
    pub(crate) fn agents(&self) -> Vec<String> {
        let server = self.connection.as_ref();
        let ticked = |name: &&String| self.agents.contains(*name) && Some(*name) != server;
        self.connections.iter().filter(ticked).cloned().collect()
    }

    /// The parts of the cluster the form describes, once it is complete.
    pub(crate) fn cluster(&self) -> Option<Vec<Part>> {
        cluster::cluster(self.connection.as_ref()?, self.address.trim(), &self.agents()).ok()
    }

    /// Keeps the choice of server valid: the open ones, starting from the active tab.
    fn read(&mut self, shell: &Shell<'_, Box<Draft>>) {
        self.connections = shell.open.clone();
        self.labels = labels(shell.entries, &shell.open);
        if self.connection.as_ref().is_none_or(|name| !self.connections.contains(name)) {
            self.connection = shell.active.clone().or_else(|| self.connections.first().cloned());
        }
    }

    pub(crate) fn busy(&self) -> bool {
        let state = self.chosen.as_ref().and_then(|chosen| chosen.state.as_ref());
        state.is_some_and(|state| state.phase.busy())
    }

    /// The engine's answer to `ReadPlanAudit`.
    pub(crate) fn audit_arrived(&mut self, records: Vec<AuditRecord>, status: AuditStatus) {
        self.history.read(records, status);
    }

    fn send(shell: &mut Shell<'_, Box<Draft>>, command: PlanCommand) {
        shell.send(Command::Feature(Envelope::new(PLANS_ID, command)));
    }
}

/// Reads and checks one blueprint file.
pub fn parse_file(path: &std::path::Path) -> Result<Box<Blueprint>, String> {
    use std::io::Read;
    let read = || -> std::io::Result<String> {
        if !std::fs::metadata(path)?.is_file() {
            return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
        }
        let mut text = String::new();
        std::fs::File::open(path)?.take(MAX_BYTES as u64 + 1).read_to_string(&mut text)?;
        Ok(text)
    };
    // A Windows editor's line endings; the engine takes line feeds only, and they are what is shown and run.
    let text = read().map_err(|error| error.to_string())?.replace("\r\n", "\n");
    Blueprint::parse(&text).map(Box::new).map_err(|error| error.to_string())
}

async fn pick() -> Option<Result<Box<Blueprint>, String>> {
    let file = rfd::AsyncFileDialog::new().add_filter("TOML", &["toml"]).pick_file().await?;
    Some(parse_file(file.path()))
}

impl FeatureView for Plans {
    type Message = Message;
    /// A change to the manifest, shown before it is committed.
    type Modal = Box<Draft>;

    const ID: FeatureId = PLANS_ID;

    fn event(&mut self, shell: &mut Shell<'_, Self::Modal>, event: &Envelope) -> Task<Message> {
        self.read(shell);
        if let Some(state) = event.payload::<PlanState>()
            && let Some(chosen) = self.chosen.as_mut()
            && chosen.run == Some(state.run)
        {
            if !state.phase.busy() {
                chosen.stopping = false;
            }
            chosen.state = Some(state.clone());
        }
        Task::none()
    }

    fn update(&mut self, shell: &mut Shell<'_, Self::Modal>, message: Message) -> Task<Message> {
        self.read(shell);
        match message {
            Message::Connection(name) => self.connection = Some(name),
            Message::Bundled(at) => {
                if let Some(blueprint) = BUNDLED.get(at) {
                    self.choose(shell, Box::new(blueprint.clone()));
                }
            }
            Message::Agent(name, true) => {
                self.agents.insert(name);
            }
            Message::Agent(name, false) => {
                self.agents.remove(&name);
            }
            Message::Address(address) => self.address = address,
            Message::Cluster => {
                if let Some(parts) = self.cluster() {
                    self.problem = None;
                    self.chosen = Some(Chosen::new(parts));
                }
            }
            Message::Connections => shell.show_connections(),
            Message::Browse => return Task::perform(pick(), Message::Loaded),
            Message::Loaded(Some(Ok(blueprint))) if !self.busy() => self.choose(shell, blueprint),
            Message::Loaded(Some(Err(problem))) => self.problem = Some(problem),
            Message::Loaded(_) => {}
            Message::Close if !self.busy() => {
                self.chosen = None;
                shell.send(Command::ReadPlanAudit);
            }
            Message::Close => {}
            Message::Entries(at) => self.history.toggle(at),
            Message::Manifest(message) => {
                let (task, ask) = self.manifest.update(message);
                if let Some(draft) = ask {
                    shell.modal(draft);
                }
                return task.map(Message::Manifest);
            }
            message => {
                let Some(chosen) = self.chosen.as_mut() else {
                    return Task::none();
                };
                match (message, chosen.run) {
                    (Message::Check, _) => {
                        if !chosen.spread() {
                            return Task::none();
                        }
                        self.runs += 1;
                        chosen.run = Some(self.runs);
                        let parts = chosen.parts.clone();
                        let (wave, pause) = (chosen.rollout, chosen.pause);
                        let command = PlanCommand::Check { run: self.runs, parts, wave, pause };
                        Self::send(shell, command);
                    }
                    (Message::Approve, Some(run)) => {
                        chosen.open.clear();
                        Self::send(shell, PlanCommand::Apply { run });
                    }
                    (Message::Continue, Some(run)) => Self::send(shell, PlanCommand::Continue { run }),
                    (Message::Pause(pause), None) => chosen.pause = pause,
                    (Message::Stop, Some(run)) => {
                        chosen.stopping = true;
                        Self::send(shell, PlanCommand::Stop { run });
                    }
                    (Message::AskRevert, _) => chosen.reverting = true,
                    (Message::CancelRevert, _) => chosen.reverting = false,
                    (Message::ApproveRevert, Some(run)) if chosen.reverting => {
                        chosen.reverting = false;
                        Self::send(shell, PlanCommand::Revert { run });
                    }
                    (Message::More(name, on), None) => {
                        if on {
                            chosen.more.insert(name);
                        } else {
                            chosen.more.remove(&name);
                        }
                    }
                    (Message::AllServers(true), None) => chosen.more = self.connections.iter().cloned().collect(),
                    (Message::AllServers(false), None) => chosen.more.clear(),
                    (Message::Pick(id), None) => {
                        let picked = self.labels.iter().filter(|label| label.id == id);
                        chosen.more.extend(picked.flat_map(|label| label.servers.iter().cloned()));
                    }
                    (Message::Wave(wave), None) => chosen.wave = wave,
                    (Message::ToggleServer(part), _) => {
                        if !chosen.open_servers.remove(&part) {
                            chosen.open_servers.insert(part);
                        }
                    }
                    (Message::Toggle(step), _) => {
                        if !chosen.open.remove(&step) {
                            chosen.open.insert(step);
                        }
                    }
                    _ => {}
                }
            }
        }
        Task::none()
    }

    fn modal<'a>(&'a self, draft: &'a Box<Draft>, palette: &'a Palette) -> Option<ModalContent<'a, Message>> {
        let content = manifest::confirm(draft, palette);
        Some(ModalContent {
            title: content.title,
            body: content.body.map(Message::Manifest),
            accept: content.accept,
            cancel: content.cancel,
            cautious: content.cautious,
            width: content.width,
        })
    }

    fn modal_accepted(&mut self, _shell: &mut Shell<'_, Self::Modal>, draft: Box<Draft>) -> Task<Message> {
        self.manifest.commit(draft).map(Message::Manifest)
    }

    fn modal_enter(&self, draft: &Box<Draft>) -> Enter {
        manifest::enter(draft)
    }

    fn rail_entry(&self) -> Option<RailEntry> {
        let title = i18n::text("gui.plans.title");
        Some(RailEntry { group: RailGroup::Server, priority: 40, title, action: SHOW })
    }

    fn page<'a>(&'a self, palette: &'a Palette, _width: f32) -> Option<Page<'a, Message>> {
        Some(Page {
            icon: Icon::Terminal,
            title: view::title(self),
            summary: view::summary(self),
            controls: view::controls(self, palette),
            body: view::body(self, palette),
        })
    }

    fn actions() -> &'static [FeatureAction] {
        &[FeatureAction { name: SHOW, title: || tr("Show plans") }]
    }

    fn run_action(&mut self, shell: &mut Shell<'_, Self::Modal>, name: &'static str) -> Task<Message> {
        if name == SHOW {
            self.read(shell);
            shell.show(PLANS_ID);
            shell.send(Command::ReadPlanAudit);
            return self.manifest.reload().map(Message::Manifest);
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests;
