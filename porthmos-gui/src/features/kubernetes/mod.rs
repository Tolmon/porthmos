//! The desktop half of the Kubernetes page: choose a server, give it a kubeconfig, look at the cluster. Nothing here
//! changes a cluster.

use iced::Task;
use porthmos_core::i18n::{self, label as tr};
use porthmos_core::{Command, Envelope, Severity};
use porthmos_feature_kubernetes::{
    Answer, Cluster, ID as KUBERNETES_ID, KubeCommand, Kubeconfig, MAX_KUBECONFIG_BYTES, Refusal, Reply,
};
use zeroize::Zeroizing;

use super::{Enter, FeatureAction, FeatureId, FeatureView, ModalContent, Page, RailEntry, RailGroup, Shell};
use crate::icons::Icon;
use crate::theme::Palette;

pub mod view;

const SHOW: &str = "show_kubernetes";
const DIALOG_WIDTH: f32 = 440.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    Namespaces,
    #[default]
    Workloads,
    Events,
}

#[derive(Debug, Clone)]
pub enum Message {
    Connection(String),
    Refresh,
    /// Open the file dialog for a kubeconfig.
    Choose,
    /// What it gave for a connection; `Ok(None)` is a closed dialog, `Err` a file that can't be a kubeconfig.
    Chosen(String, Result<Option<Kubeconfig>, ()>),
    /// Use a kubeconfig that runs programs or reads files.
    Allow,
    Forget,
    Tab(Tab),
    /// A namespace, or all of them.
    Namespace(Option<String>),
    Logs(String, String),
    Back,
    /// Go and connect to a server.
    Connections,
}

/// The dialog that asks before a kubeconfig is thrown away.
#[derive(Debug, Clone, PartialEq)]
pub struct Modal(String);

/// The logs of one pod; `lines` is `None` while they are on the way.
pub(crate) struct Logs {
    pub(crate) namespace: String,
    pub(crate) pod: String,
    pub(crate) lines: Option<Result<Vec<String>, Refusal>>,
}

#[derive(Default)]
pub struct Kubernetes {
    pub(crate) connections: Vec<String>,
    pub(crate) connection: Option<String>,
    /// The server the latest request was for.
    asked: Option<String>,
    run: u64,
    /// The latest request for the cluster, and for logs.
    cluster_run: u64,
    logs_run: u64,
    /// `None` while it is on the way.
    answer: Option<Result<Cluster, Refusal>>,
    pub(crate) namespace: Option<String>,
    pub(crate) tab: Tab,
    logs: Option<Logs>,
}

async fn choose(connection: String) -> Message {
    let read = async {
        let Some(file) = rfd::AsyncFileDialog::new().pick_file().await else {
            return Ok(None);
        };
        let path = file.path().to_path_buf();
        tokio::task::spawn_blocking(move || read_kubeconfig(&path)).await.map_err(|_| ())?.map(Some)
    };
    let found = read.await;
    Message::Chosen(connection, found)
}

/// Never reads more than a kubeconfig can be, whatever was picked.
fn read_kubeconfig(path: &std::path::Path) -> Result<Kubeconfig, ()> {
    use std::io::Read;

    let file = std::fs::File::open(path).map_err(drop)?;
    if !file.metadata().map_err(drop)?.is_file() {
        return Err(());
    }
    let mut text = Zeroizing::new(String::new());
    file.take(MAX_KUBECONFIG_BYTES as u64 + 1).read_to_string(&mut text).map_err(drop)?;
    Kubeconfig::new(text).ok_or(())
}

impl Kubernetes {
    /// Keeps the choice of server valid: the open ones, starting from the active tab.
    fn read(&mut self, shell: &Shell<'_, Modal>) {
        self.connections = shell.open.clone();
        if self.connection.as_ref().is_none_or(|name| !self.connections.contains(name)) {
            self.connection = shell.active.clone().or_else(|| self.connections.first().cloned());
            self.namespace = None;
        }
    }

    fn send(&mut self, shell: &mut Shell<'_, Modal>, command: KubeCommand) {
        shell.send(Command::Feature(Envelope::new(KUBERNETES_ID, command)));
    }

    /// Sends a request whose answer is the cluster.
    fn ask(&mut self, shell: &mut Shell<'_, Modal>, command: impl FnOnce(u64, String) -> KubeCommand) {
        let Some(connection) = self.connection.clone() else {
            return;
        };
        self.run += 1;
        self.cluster_run = self.run;
        self.answer = None;
        self.logs = None;
        self.asked = Some(connection.clone());
        let command = command(self.run, connection);
        self.send(shell, command);
    }

    fn load(&mut self, shell: &mut Shell<'_, Modal>) {
        let namespace = self.namespace.clone();
        self.ask(shell, |run, connection| KubeCommand::Load { run, connection, namespace });
    }

    fn ask_logs(&mut self, shell: &mut Shell<'_, Modal>, namespace: String, pod: String) {
        let Some(connection) = self.asked.clone().filter(|asked| Some(asked) == self.connection.as_ref()) else {
            return;
        };
        self.run += 1;
        self.logs_run = self.run;
        let command = KubeCommand::Logs { run: self.run, connection, namespace: namespace.clone(), pod: pod.clone() };
        self.logs = Some(Logs { namespace, pod, lines: None });
        self.send(shell, command);
    }

    /// The cluster of the chosen server, never one left over from another.
    pub(crate) fn current(&self) -> Option<&Result<Cluster, Refusal>> {
        self.answer.as_ref().filter(|_| self.asked == self.connection)
    }

    pub(crate) fn waiting(&self) -> bool {
        self.answer.is_none() && self.asked.is_some() && self.asked == self.connection
    }

    pub(crate) fn logs(&self) -> Option<&Logs> {
        self.logs.as_ref().filter(|_| self.asked == self.connection)
    }
}

impl FeatureView for Kubernetes {
    type Message = Message;
    type Modal = Modal;

    const ID: FeatureId = KUBERNETES_ID;

    fn event(&mut self, shell: &mut Shell<'_, Modal>, event: &Envelope) -> Task<Message> {
        self.read(shell);
        match event.payload::<Answer>() {
            Some(Answer { run, reply: Reply::Cluster(cluster) }) if *run == self.cluster_run => {
                if let Ok(Cluster::Loaded(overview)) = cluster {
                    self.namespace = overview.namespace.clone();
                }
                self.answer = Some(cluster.clone());
            }
            Some(Answer { run, reply: Reply::Logs(lines) }) if *run == self.logs_run => {
                if let Some(logs) = self.logs.as_mut() {
                    logs.lines = Some(lines.clone());
                }
            }
            _ => {}
        }
        Task::none()
    }

    fn update(&mut self, shell: &mut Shell<'_, Modal>, message: Message) -> Task<Message> {
        self.read(shell);
        match message {
            Message::Connection(name) => {
                self.connection = Some(name);
                self.namespace = None;
                self.load(shell);
            }
            Message::Refresh => match self.logs().map(|logs| (logs.namespace.clone(), logs.pod.clone())) {
                Some((namespace, pod)) => self.ask_logs(shell, namespace, pod),
                None => self.load(shell),
            },
            Message::Choose => {
                if let Some(connection) = self.connection.clone() {
                    return Task::perform(choose(connection), |message| message);
                }
            }
            Message::Chosen(connection, Ok(Some(kubeconfig))) => {
                // The dialog was opened for one server; it must not reach another.
                if self.connections.contains(&connection) {
                    self.connection = Some(connection);
                    self.namespace = None;
                    self.ask(shell, |run, connection| KubeCommand::Add { run, connection, kubeconfig });
                }
            }
            Message::Chosen(_, Ok(None)) => {}
            Message::Chosen(_, Err(())) => shell.notice(Severity::Warning, i18n::text("gui.kube.bad_file")),
            Message::Allow => {
                let namespace = self.namespace.clone();
                self.ask(shell, |run, connection| KubeCommand::Allow { run, connection, namespace });
            }
            Message::Forget => {
                if let Some(connection) = self.connection.clone() {
                    shell.modal(Modal(connection));
                }
            }
            Message::Tab(tab) => self.tab = tab,
            Message::Namespace(namespace) => {
                self.namespace = namespace;
                self.tab = Tab::Workloads;
                self.load(shell);
            }
            Message::Logs(namespace, pod) => self.ask_logs(shell, namespace, pod),
            Message::Back => self.logs = None,
            Message::Connections => shell.show_connections(),
        }
        Task::none()
    }

    fn rail_entry(&self) -> Option<RailEntry> {
        let title = i18n::text("gui.kube.title");
        Some(RailEntry { group: RailGroup::Server, priority: 37, title, action: SHOW })
    }

    fn page<'a>(&'a self, palette: &'a Palette, _width: f32) -> Option<Page<'a, Message>> {
        Some(Page {
            icon: Icon::RailKubernetes,
            title: i18n::text("gui.kube.title"),
            summary: view::summary(self),
            controls: view::controls(self, palette),
            body: view::body(self, palette),
        })
    }

    fn actions() -> &'static [FeatureAction] {
        &[FeatureAction { name: SHOW, title: || tr("Show Kubernetes") }]
    }

    fn run_action(&mut self, shell: &mut Shell<'_, Modal>, name: &'static str) -> Task<Message> {
        if name == SHOW {
            self.read(shell);
            shell.show(KUBERNETES_ID);
            self.load(shell);
        }
        Task::none()
    }

    fn modal<'a>(&'a self, modal: &'a Modal, palette: &'a Palette) -> Option<ModalContent<'a, Message>> {
        Some(ModalContent {
            title: tr("Forget kubeconfig"),
            body: view::forget(&modal.0, palette),
            accept: tr("Forget"),
            cancel: tr("Cancel"),
            cautious: true,
            width: DIALOG_WIDTH,
        })
    }

    fn modal_accepted(&mut self, shell: &mut Shell<'_, Modal>, modal: Modal) -> Task<Message> {
        self.read(shell);
        if self.connections.contains(&modal.0) {
            self.connection = Some(modal.0);
        }
        self.namespace = None;
        self.ask(shell, |run, connection| KubeCommand::Forget { run, connection });
        Task::none()
    }

    fn modal_enter(&self, _modal: &Modal) -> Enter {
        Enter::Declines
    }
}

#[cfg(test)]
mod tests;
