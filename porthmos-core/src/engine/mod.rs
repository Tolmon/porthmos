mod command;
mod event;
mod features;
mod handlers;
mod host;
mod prompter;
#[cfg(test)]
mod report_guards {
    mod tests;
}
mod session_book;

use crate::i18n;
use porthmos_exec::Exec;
use porthmos_protocol::Connected;
use std::{path::PathBuf, sync::Arc, time::Duration};

pub use command::{
    AgentId, CardAnswer, CardId, CardText, Command, Location, LogId, Passphrase, ProviderKey, RequestId, RunId,
    SessionId, SignInUrl, TerminalId, ToolActor, ToolArguments,
};
pub use event::{
    ApprovalAsk, ApprovalCard, AuditStatus, ContainersState, Event, LogState, MonitorState, PortsState, ProviderStatus,
    RunsAs, ServicesState, SnippetOutcome, SnippetResult, ToolListing, ToolReply,
};
pub use features::ListedContainers;
use host::Host;
use porthmos_files::feature::Files;
use porthmos_kernel::Feature;
use porthmos_protocol::Protocol;
use porthmos_server_tools::{Request, ServerTools};
#[cfg(test)]
pub(crate) use porthmos_transfers::feature::PlanningScan;
use porthmos_transfers::feature::{TransferEvent, Transfers};
use porthmos_vfs::{Environment, FileSystem, VfsPath};
use prompter::PendingQuestions;
pub(crate) type Reporter = porthmos_kernel::Reporter<Event>;
use session_book::SessionBook;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::{
    ConnectionState, Message, Paths, Severity,
    config::{
        bookmarks::Bookmarks,
        settings::{EditSettings, TransferSettings},
    },
    history::History,
    profiles::ConnectionEntry,
    secrets::Secrets,
    tasks::{Scope, Tasks},
};

pub(crate) const PROGRESS_SNAPSHOT_INTERVAL: Duration = Duration::from_millis(100);
pub(crate) const PERSIST_INTERVAL: Duration = Duration::from_millis(250);
pub(crate) const SHUTDOWN_GRACE: Duration = Duration::from_millis(500);
pub(crate) const PERSIST_FLUSH_GRACE: Duration = Duration::from_secs(5);
pub(crate) const EDIT_UPLOAD_GRACE: Duration = Duration::from_secs(30);

pub(crate) enum Internal {
    Connected {
        entry: ConnectionEntry,
        protocol: Arc<dyn Protocol>,
        connected: Box<Connected>,
        typed: Option<prompter::TypedPassword>,
    },
    ConnectFailed {
        name: String,
        message: Message,
        retryable: bool,
    },
    ReconnectDue {
        name: String,
        attempt: u32,
    },
    KeyringProbed {
        available: bool,
    },
    DataKeyFound {
        found: crate::secrets::DataKeyFound,
        start_over: bool,
    },
    LocalDataSealed {
        problems: Vec<String>,
    },
    AuditVerified(AuditStatus),
    AuditRead {
        records: Vec<porthmos_audit::Record>,
        status: AuditStatus,
    },
    ChangeAuditRead {
        records: Vec<porthmos_audit::Record>,
        status: AuditStatus,
    },
    PlanAuditRead {
        records: Vec<porthmos_audit::Record>,
        status: AuditStatus,
    },
    /// A task result or a message from another feature, for the feature the envelope names.
    Feature(porthmos_kernel::Envelope),
    SnippetRan {
        run: RunId,
        connection: String,
        outcome: SnippetOutcome,
    },
    ToolFinished {
        call: RunId,
        generation: u64,
        outcome: Result<ToolReply, Message>,
    },
    AgentReady {
        agent: AgentId,
        generation: u64,
        provider: handlers::KeyedProvider,
    },
    AgentEvent {
        agent: AgentId,
        generation: u64,
        event: porthmos_agent::AgentEvent,
    },
    AgentIdle {
        agent: AgentId,
        generation: u64,
    },
    AgentAsked {
        agent: AgentId,
        generation: u64,
        question: handlers::Question,
        reply: tokio::sync::oneshot::Sender<porthmos_broker::ConsentAnswer>,
    },
    AgentCardExpired {
        agent: AgentId,
        card: CardId,
    },
    Desk(handlers::DeskAction),
    ContainerFiles {
        parent: SessionId,
        name: String,
        fs: Arc<dyn FileSystem>,
    },
    SessionHealth {
        session: SessionId,
        healthy: bool,
    },
    FolderShown {
        location: Location,
        path: VfsPath,
    },
    KeyringDone(handlers::KeyringDone),
    PersistFailed {
        path: PathBuf,
        message: String,
        tag: u64,
    },
    TaskPanicked {
        name: &'static str,
        scope: Scope,
        message: String,
    },
    #[cfg(feature = "update")]
    UpdateCheckDue,
    #[cfg(feature = "update")]
    UpdateProgress {
        version: String,
        downloaded: u64,
        total: u64,
    },
    #[cfg(feature = "update")]
    UpdateStaged {
        manual: bool,
        version: String,
        result: Result<crate::update::Staged, crate::update::StageError>,
    },
    #[cfg(feature = "update")]
    UpdateChecked {
        manual: bool,
        result: Result<crate::update::Outcome, crate::update::CheckError>,
    },
}

pub(crate) struct LiveSession {
    name: String,
    entry: ConnectionEntry,
    protocol: Arc<dyn Protocol>,
    fs: Arc<dyn FileSystem>,
    exec: Option<Arc<dyn Exec>>,
}

pub(crate) struct Graces {
    pub(crate) shutdown: Duration,
    pub(crate) upload: Duration,
    pub(crate) flush: Duration,
}

impl Default for Graces {
    fn default() -> Self {
        Self { shutdown: SHUTDOWN_GRACE, upload: EDIT_UPLOAD_GRACE, flush: PERSIST_FLUSH_GRACE }
    }
}

pub(crate) struct Engine {
    host: Host,
    events: UnboundedSender<Event>,
    internal: UnboundedSender<Internal>,
    tasks: Tasks,
    reporter: Reporter,
    pub(crate) finished: Option<tokio::sync::watch::Sender<bool>>,
    pub(crate) grace: Graces,
    pub(crate) state_guard: handlers::StateGuard,
    pub(crate) ui_state: crate::state::UiState,
    writer: crate::persist::writer::Writer,
    book: SessionBook,
    questions: PendingQuestions,
    /// The transfers feature. It is held by its type so its commands are plain calls; see `with_transfers`.
    transfer: Option<Transfers>,
    /// File browsing, held by its type like `transfer`; see `with_files`.
    files: Option<Files<Event>>,
    pub(crate) snippets: crate::config::snippets::Snippets,
    secrets: Secrets,
    pub(crate) audit: Option<crate::local_data::audit::SealedAudit>,
    pub(crate) redaction: crate::config::RedactionSettings,
    last_used: handlers::LastUsedLog,
    reopen: handlers::ReopenState,
    reconnect: handlers::ReconnectState,
    features: porthmos_kernel::Features,
    feature_history: std::sync::Mutex<Vec<Box<dyn std::any::Any + Send>>>,
    snippet_run: handlers::SnippetRun,
    tool_run: handlers::ToolRun,
    agent_run: handlers::AgentRun,
    agent_settings: crate::config::AgentSettings,
    provider_settings: crate::config::ProviderSettings,
    /// What `porthmos-server-tools` last listed, kept to answer other features.
    listed_containers: porthmos_server_tools::Listing,
    history: handlers::HistoryLog,
    keyring: handlers::KeyringState,
    import: porthmos_connections::import::feature::Import,
    #[cfg_attr(not(feature = "update"), allow(dead_code))]
    update: handlers::UpdateEngine,
}

pub(crate) struct EngineParts {
    pub(crate) paths: Paths,
    pub(crate) env: Environment,
    pub(crate) protocols: Vec<Arc<dyn Protocol>>,
    pub(crate) local_fs: Arc<dyn FileSystem>,
    pub(crate) transfers: TransferSettings,
    pub(crate) bookmarks: Bookmarks,
    pub(crate) features: Vec<Box<dyn porthmos_kernel::Feature>>,
    pub(crate) node_services: Option<porthmos_server_tools::NodeServices>,
    pub(crate) node_health: Option<porthmos_server_tools::NodeHealth>,
    pub(crate) snippets: crate::config::snippets::Snippets,
    pub(crate) secrets: Secrets,
    pub(crate) redaction: crate::config::RedactionSettings,
    pub(crate) agent: crate::config::AgentSettings,
    pub(crate) providers: crate::config::ProviderSettings,
    pub(crate) history: History,
    pub(crate) last_used: crate::last_used::LastUsed,
    pub(crate) edit: EditSettings,
    pub(crate) search: crate::config::SearchSettings,
    pub(crate) update: crate::config::UpdateSettings,
    pub(crate) reopen: crate::config::ReopenMode,
    pub(crate) reconnect: bool,
    pub(crate) update_record: crate::update::record::UpdateRecord,
    pub(crate) updater: Option<crate::update::SharedUpdater>,
    pub(crate) update_timing: crate::update::UpdateTiming,
    pub(crate) executable: Option<PathBuf>,
    #[cfg(feature = "update")]
    pub(crate) identity: crate::update::AppIdentity,
    pub(crate) publish_interval: Duration,
    pub(crate) persist_interval: Duration,
}

impl Engine {
    pub(crate) fn new(parts: EngineParts, events: UnboundedSender<Event>, internal: UnboundedSender<Internal>) -> Self {
        let waiting = events.clone();
        parts.secrets.on_waiting(move |waiting_now| {
            let _ = waiting.send(Event::KeyringWaiting { waiting: waiting_now });
        });
        let panics = internal.clone();
        let tasks = Tasks::new(move |name, scope, message| {
            let _ = panics.send(Internal::TaskPanicked { name, scope, message });
        });
        let failures = internal.clone();
        let writer = crate::persist::writer::Writer::new(tasks.clone(), parts.persist_interval, move |failure| {
            let _ = failures.send(Internal::PersistFailed {
                path: failure.path,
                message: failure.message,
                tag: failure.tag,
            });
        });
        let reporter = Reporter::new(events.clone());
        let host = Host::new(parts.paths, parts.env, parts.protocols, parts.local_fs);
        let agent_run = handlers::AgentRun::new(parts.secrets.clone(), reporter.clone(), &host.paths.state_dir);
        let transfer = Transfers::new(porthmos_transfers::feature::Setup {
            local_fs: host.local_fs.clone(),
            store: Box::new(crate::transfer::saved::FileStore::new(host.paths.clone())),
            clock: host.clock,
            publish_interval: parts.publish_interval,
            max_parallel: parts.transfers.max_parallel,
            on_conflict: parts.transfers.on_conflict,
        });
        let mut features = parts.features;
        let listed_containers = porthmos_server_tools::Listing::default();
        features.push(Box::new(
            ServerTools::new(listed_containers.clone())
                .with_node_services(parts.node_services)
                .with_node_health(parts.node_health),
        ));
        let shown = internal.clone();
        let files = Files::new(porthmos_files::feature::Setup {
            local_fs: host.local_fs.clone(),
            events: events.clone(),
            folder_shown: Arc::new(move |location, path| {
                let _ = shown.send(Internal::FolderShown { location, path });
            }),
            search_max_depth: parts.search.max_depth,
            search_max_results: parts.search.max_results,
            bookmarks: parts.bookmarks,
            bookmarks_file: host.paths.bookmarks_file(),
            edit: porthmos_files::feature::EditSetup {
                settings: parts.edit,
                env: host.env.clone(),
                dir: host.paths.edit_dir(),
                clock: host.clock,
                local_offset: host.local_offset,
            },
        });
        Self {
            host,
            events,
            internal,
            tasks,
            reporter,
            finished: None,
            grace: Graces::default(),
            state_guard: handlers::StateGuard::default(),
            ui_state: crate::state::UiState::default(),
            writer,
            book: SessionBook::default(),
            questions: PendingQuestions::default(),
            transfer: Some(transfer),
            files: Some(files),
            snippets: parts.snippets,
            secrets: parts.secrets,
            audit: None,
            redaction: parts.redaction,
            last_used: handlers::LastUsedLog::new(parts.last_used),
            reopen: handlers::ReopenState::new(parts.reopen),
            reconnect: handlers::ReconnectState::new(parts.reconnect),
            features: porthmos_kernel::Features::new(features),
            feature_history: Default::default(),
            snippet_run: handlers::SnippetRun::default(),
            tool_run: handlers::ToolRun::new(parts.agent.commands.clone()),
            agent_run,
            agent_settings: parts.agent,
            provider_settings: parts.providers,
            listed_containers,
            history: handlers::HistoryLog::new(parts.history),
            keyring: handlers::KeyringState::default(),
            import: Default::default(),
            update: handlers::UpdateEngine::new(
                parts.update,
                parts.update_record,
                parts.updater,
                parts.update_timing,
                parts.executable,
                #[cfg(feature = "update")]
                parts.identity,
            ),
        }
    }

    pub(crate) async fn run(
        mut self, mut commands: UnboundedReceiver<Command>, mut internal: UnboundedReceiver<Internal>,
    ) {
        loop {
            tokio::select! {
                command = commands.recv() => match command {
                    Some(Command::Shutdown) | None => break,
                    Some(command) => self.handle_command(command),
                },
                Some(done) = internal.recv() => self.handle_internal(done),
            }
        }
        self.shutdown_work(&mut internal).await;
    }

    fn apply_late_result(&mut self, done: Internal) {
        match done {
            Internal::KeyringDone(done) => self.finish_keyring_job(done),
            Internal::Feature(envelope) if porthmos_files::feature::is_upload_result(&envelope) => {
                self.route_to_feature(envelope)
            }
            Internal::PersistFailed { path, message, tag } => self.persist_failed(path, message, tag),
            // a change that ends now is still reported
            Internal::Feature(envelope) if envelope.to() == porthmos_server_tools::ID => {
                self.route_to_feature(envelope)
            }
            _ => {}
        }
    }

    async fn apply_results_until<F: std::future::Future>(
        &mut self, internal: &mut UnboundedReceiver<Internal>, future: F,
    ) {
        tokio::pin!(future);
        loop {
            tokio::select! {
                _ = &mut future => break,
                Some(done) = internal.recv() => self.apply_late_result(done),
            }
        }
    }

    async fn shutdown_work(&mut self, internal: &mut UnboundedReceiver<Internal>) {
        self.shutdown_features();
        self.tasks.cancel_all();
        let _ = tokio::time::timeout(self.grace.flush, self.writer.flush()).await;
        self.writer.close();
        self.keyring.close_queue();
        let tasks = self.tasks.clone();
        if tasks.live_names().contains(&"edit-upload") {
            self.apply_results_until(internal, tasks.wait_for_name("edit-upload", self.grace.upload)).await;
        }
        self.apply_results_until(internal, tasks.shutdown(self.grace.shutdown)).await;
        let _ = tokio::time::timeout(self.grace.shutdown, self.agent_run.forget_transcripts()).await;
        while let Ok(done) = internal.try_recv() {
            self.apply_late_result(done);
        }
        if let Some(finished) = self.finished.take() {
            let _ = finished.send(true);
        }
    }

    pub(crate) fn handle_command(&mut self, command: Command) {
        match command {
            Command::Connect { profile } => self.connect(&profile),
            Command::StartOverLocalData => self.start_over_local_data(),
            Command::ReopenConnections => self.reopen_connections(),
            Command::ActiveConnection { session } => self.remember_active_connection(session),
            Command::SetReopenMode { mode } => self.set_reopen_mode(mode),
            Command::SetReconnect { enabled } => self.set_reconnect(enabled),
            Command::Disconnect { session } => {
                self.stop_reconnecting_session(session);
                self.disconnect(session);
            }
            Command::TestConnection { test_id, original, draft } => self.test_connection(test_id, original, *draft),
            Command::CancelTest => self.cancel_test(),
            Command::Answer { request_id, answer, save } => self.questions.answer(request_id, answer, save),
            Command::PrepareShell { session, directory } => self.prepare_shell(session, directory),
            Command::PrepareLocalShell { directory } => self.prepare_local_shell(&directory),

            Command::ListKeys => self.list_keys(),
            Command::GenerateKey { kind, name, comment, passphrase } => {
                self.generate_key(kind, name, comment, passphrase)
            }
            Command::ImportKey { path, name, passphrase } => self.import_key(path, name, passphrase),
            Command::SetConnectionIdentity { connection, path } => self.set_connection_identity(&connection, path),
            Command::SetConnectionCertificate { connection, identity_file, certificate_file } => {
                self.set_connection_certificate(&connection, identity_file, certificate_file)
            }
            Command::InstallKey { connection, public_line } => self.install_key(connection, public_line),
            Command::ListAuthorizedKeys { connection } => self.list_authorized_keys(connection),
            Command::RemoveAuthorizedKey { connection, fingerprint } => {
                self.remove_authorized_key(connection, fingerprint)
            }
            Command::SaveSnippet { original, snippet } => self.save_snippet(original, *snippet),
            Command::DeleteSnippet { name } => self.delete_snippet(&name),
            Command::ImportSnippets { path } => self.import_snippets(&path),
            Command::ExportSnippets { path } => self.export_snippets(&path),
            Command::RunSnippet { run, command, connections } => self.run_snippet(run, command, connections),
            Command::CancelSnippetRun { run, connection } => self.cancel_snippet_run(run, connection),
            Command::RunTool { call, actor, connection, tool, arguments } => {
                self.run_tool(call, actor, connection, tool, arguments)
            }
            Command::CancelTool { call } => self.cancel_tool(call),
            Command::ListTools { actor } => self.list_tools(&actor),
            Command::AgentSend { agent, session, text, mode, model } => {
                self.agent_send(agent, session, text, mode, model)
            }
            Command::AgentCancel { agent } => self.agent_cancel(agent),
            Command::AgentReset { agent } => self.agent_reset(agent),
            Command::ListConversations { connection } => self.list_conversations(connection),
            Command::OpenConversation { agent, session, id } => self.open_conversation(agent, session, id),
            Command::DeleteConversation { connection, id } => self.delete_conversation(connection, id),
            Command::RenameConversation { connection, id, title } => self.rename_conversation(connection, id, title),
            Command::AgentDecide { agent, card, answer, reason, sudo_password } => {
                self.agent_decide(agent, card, answer, reason, sudo_password)
            }
            Command::SetProviderKey { provider, key } => self.set_provider_key(provider, key),
            Command::SetAgentSettings { provider, model } => self.set_agent_settings(provider, &model),
            Command::SetEndpoint { provider, address, runs_here, context_window } => {
                let settings = crate::config::EndpointSettings { address, runs_here, context_window };
                self.provider_settings.set(provider, settings);
            }
            Command::RemoveProvider { provider } => self.remove_provider(provider),
            Command::ListProviders => self.list_providers(),
            Command::ListModels { provider, request } => self.list_models(provider, request),
            Command::ChatGptSignIn => self.chatgpt_sign_in(),
            Command::ChatGptSignOut => self.chatgpt_sign_out(),
            Command::CopilotSignIn { download_confirmed } => self.copilot_sign_in(download_confirmed),
            Command::CopilotCancel => self.copilot_cancel(),
            Command::CopilotSignOut { remove_runtime } => self.copilot_sign_out(remove_runtime),
            Command::Feature(envelope) => self.route_to_feature(envelope),
            Command::StartMonitor { session } => self.ask_server_tools(Request::StartMonitor { session }),
            Command::RefreshMonitor { session, pair } => {
                self.ask_server_tools(Request::RefreshMonitor { session, pair })
            }
            Command::StopMonitor { session } => self.ask_server_tools(Request::StopMonitor { session }),
            Command::StartPorts { session } => self.ask_server_tools(Request::StartPorts { session }),
            Command::RefreshPorts { session } => self.ask_server_tools(Request::RefreshPorts { session }),
            Command::StopPorts { session } => self.ask_server_tools(Request::StopPorts { session }),
            Command::CheckConnectivity { session, check } => {
                self.ask_server_tools(Request::CheckConnectivity { session, check })
            }
            Command::StartServices { session } => self.ask_server_tools(Request::StartServices { session }),
            Command::RefreshServices { session } => self.ask_server_tools(Request::RefreshServices { session }),
            Command::StopServices { session } => self.ask_server_tools(Request::StopServices { session }),
            Command::StartContainers { session } => self.ask_server_tools(Request::StartContainers { session }),
            Command::RefreshContainers { session } => self.ask_server_tools(Request::RefreshContainers { session }),
            Command::StopContainers { session } => self.ask_server_tools(Request::StopContainers { session }),
            Command::ContainerAction { session, container, verb } => {
                self.ask_server_tools(Request::ContainerAction { session, container, verb })
            }
            Command::ContainerDetails { session, container } => {
                self.ask_server_tools(Request::ContainerDetails { session, container })
            }
            Command::ContainerStats { session } => self.ask_server_tools(Request::ContainerStats { session }),
            Command::OpenContainerFiles { session, container } => {
                self.ask_server_tools(Request::OpenContainerFiles { session, container })
            }
            Command::ListDocker { session, kind } => self.ask_server_tools(Request::ListDocker { session, kind }),
            Command::DockerTask { session, task } => self.ask_server_tools(Request::DockerTask { session, task }),
            Command::DockerAction { session, kind, reference, verb } => {
                self.ask_server_tools(Request::DockerAction { session, kind, reference, verb })
            }
            Command::DockerDetails { session, kind, reference } => {
                self.ask_server_tools(Request::DockerDetails { session, kind, reference })
            }
            Command::StartLog { id, session, source, initial_lines } => {
                self.ask_server_tools(Request::StartLog { id, session, source, initial_lines })
            }
            Command::StopLog { id } => self.ask_server_tools(Request::StopLog { id }),
            Command::ServiceAction { session, unit, verb } => {
                self.ask_server_tools(Request::ServiceAction { session, unit, verb })
            }
            Command::ServiceStatus { session, unit } => self.ask_server_tools(Request::ServiceStatus { session, unit }),
            Command::SignalProcess { session, pid, name, signal } => {
                self.ask_server_tools(Request::SignalProcess { session, pid, name, signal })
            }
            Command::ReniceProcess { session, pid, name, nice } => {
                self.ask_server_tools(Request::ReniceProcess { session, pid, name, nice })
            }
            Command::RememberPanel { kind, settings } => self.remember_panel(kind, &settings),
            Command::RememberOpenGroups { groups } => self.remember_open_groups(groups),
            Command::RememberTwoPanes { shown } => self.remember_two_panes(shown),
            Command::List { location, path } => self.with_files(|f, cx| f.list(cx, location, path)),
            Command::Reveal { location, path } => self.with_files(|f, cx| f.reveal(cx, location, path)),
            Command::Navigate { location, from, to } => self.with_files(|f, cx| f.navigate(cx, location, &from, to)),
            Command::GoToPath { location, from, text } => {
                self.with_files(|f, cx| f.go_to_path(cx, location, from, text))
            }
            Command::CompletePath { location, from, text } => {
                self.with_files(|f, cx| f.complete_path(cx, location, from, text))
            }
            Command::CreateDir { location, path } => self.with_files(|f, cx| f.create_dir(cx, location, path)),
            Command::Rename { location, from, to } => self.with_files(|f, cx| f.rename(cx, location, from, to)),
            Command::Delete { location, paths } => self.with_files(|f, cx| f.delete(cx, location, paths)),
            Command::SetPermissions { location, paths, mode, recursive } => {
                self.with_files(|f, cx| f.set_permissions(cx, location, paths, mode, recursive))
            }
            Command::CountContents { request_id, location, folders } => {
                self.with_files(|f, cx| f.count_contents(cx, request_id, location, folders))
            }
            Command::CancelCount => self.with_files(|f, cx| f.cancel_count(cx)),
            Command::Measure { request_id, location, paths } => {
                self.with_files(|f, cx| f.measure(cx, request_id, location, paths))
            }
            Command::Checksum { request_id, location, paths } => {
                self.with_files(|f, cx| f.checksum(cx, request_id, location, paths))
            }
            Command::CancelProperties { request_id } => self.with_files(|f, cx| f.cancel_properties(cx, request_id)),
            Command::Copy { from, entries, to, dest_dir } => {
                self.with_transfers(|t, cx| t.copy(cx, from, entries, to, dest_dir))
            }
            Command::Move { from, entries, to, dest_dir } => {
                self.with_transfers(|t, cx| t.move_entries(cx, from, entries, to, dest_dir))
            }
            Command::SetSpeedLimit { bytes_per_second } => self.set_speed_limit(bytes_per_second),
            Command::Preview { request_id, location, path } => {
                self.with_files(|f, cx| f.preview_now(cx, request_id, location, path))
            }
            Command::PreviewHint { request_id, location, path } => {
                self.with_files(|f, cx| f.hint_preview(cx, request_id, location, path))
            }
            Command::CancelPreview { slot } => self.with_files(|f, cx| f.cancel_preview(cx, slot)),
            Command::ResolveConflicts { batch_id, answers } => {
                self.with_transfers(|t, cx| t.resolve_conflicts(cx, batch_id, answers))
            }
            Command::CancelAllTransfers => {
                self.with_files(|f, cx| f.cancel_edit_downloads(cx));
                self.with_transfers(|t, cx| t.cancel_all_copies(cx));
            }
            Command::CancelRow { kind } => self.with_transfers(|t, cx| t.cancel_row(cx, kind)),
            Command::PauseRow { kind } => self.with_transfers(|t, cx| t.pause_row(cx, kind)),
            Command::ResumeRow { kind } => self.with_transfers(|t, cx| t.resume_row(cx, kind)),
            Command::ReorderRow { kind, earlier } => self.with_transfers(|t, cx| t.reorder_row(cx, kind, earlier)),
            Command::RetryRow { kind } => self.with_transfers(|t, cx| t.retry_row(cx, kind)),
            Command::ClearFinished => self.with_transfers(|t, cx| t.clear_finished_rows(cx)),
            Command::CheckForUpdate { manual } => self.check_for_update(manual),
            Command::Search { request_id, location, root, pattern } => {
                self.with_files(|f, cx| f.search(cx, request_id, location, root, pattern))
            }
            Command::CancelSearch => self.with_files(|f, cx| f.cancel_search(cx)),
            Command::ListProfiles => self.list_profiles(),
            Command::VerifyAudit => self.verify_audit(),
            Command::ReadAudit => self.read_audit(),
            Command::ReadPlanAudit => self.read_plan_audit(),
            Command::ReadChangeAudit => self.read_change_audit(),
            Command::SetCommandRules { rules } => self.set_command_rules(rules),
            Command::SetRedaction { redaction } => self.redaction = redaction,
            Command::SetAgentPolicies { policies } => self.agent_settings.policies = policies,
            Command::SaveProfile { original, draft } => self.save_profile(original, *draft),
            Command::DeleteProfile { name } => self.delete_profile(&name),
            Command::SaveSshLabels { name, group, tags, environment, local_model_only, color, policy } => {
                self.save_ssh_labels(&name, &group, &tags, &environment, local_model_only, &color, &policy)
            }
            Command::MoveSshLabels { from, to } => self.move_ssh_labels(&from, &to),
            Command::ForgetSshLabels { name } => self.forget_ssh_labels(&name),
            Command::RememberSaveChoice { save } => self.remember_save_choice(save),
            Command::ForgetSshPassword { alias } => self.forget_ssh_password(&alias),
            Command::AddBookmark { label, location, path } => {
                self.with_files(|f, cx| f.add_bookmark(cx, label, location, path))
            }
            Command::RemoveBookmark { index } => self.with_files(|f, cx| f.remove_bookmark(cx, index)),
            Command::ListHistory => self.publish_history(),
            Command::ClearHistory => self.clear_history(),
            Command::EditFile { location, path } => self.with_files(|f, cx| f.edit_file(cx, location, path)),
            Command::FinishEdit { edit_id, exit } => self.with_files(|f, cx| f.finish_edit(cx, edit_id, exit)),
            Command::ResolveEdit { edit_id, choice } => self.with_files(|f, cx| f.resolve_edit(cx, edit_id, choice)),
            Command::ShowEditDiff { edit_id } => self.with_files(|f, cx| f.show_edit_diff(cx, edit_id)),
            Command::StartSync { session, local_dir, remote_dir, options } => {
                self.with_transfers(|t, cx| t.start_sync(cx, session, local_dir, remote_dir, options))
            }
            Command::RunSync { sync_id, choices } => self.with_transfers(|t, cx| t.run_sync(cx, sync_id, choices)),
            Command::CancelSync { sync_id } => self.with_transfers(|t, cx| t.cancel_sync(cx, sync_id)),
            Command::ReadImport { import_id, source, path } => self.read_import(import_id, source, path),
            Command::RunImport { import_id, rows } => self.run_import(import_id, rows),
            Command::CancelImport { import_id } => self.cancel_import(import_id),
            Command::Shutdown => {}
        }
        self.after_command();
    }

    fn recover_from_panic(&mut self, name: &'static str, scope: Scope, message: &str) {
        tracing::error!(target: "porthmos::tasks", task = name, "{message}");
        let failed = i18n::text_with("engine.task_failed", &[("name", name)]);
        match scope {
            #[cfg(feature = "update")]
            _ if matches!(name, "update-check" | "update-stage") => self.update_task_panicked(),
            _ => {
                if !self.task_panicked(name, scope) {
                    self.announce(Severity::Error, failed);
                }
            }
        }
    }

    pub(crate) fn handle_internal(&mut self, done: Internal) {
        match done {
            Internal::Connected { entry, protocol, connected, typed } => {
                self.finish_connect(entry, protocol, *connected, typed)
            }
            Internal::ReconnectDue { name, attempt } => self.reconnect_due(name, attempt),
            Internal::ConnectFailed { name, message, retryable } => {
                self.book.connecting.remove(&name);
                self.snippet_connect_failed(&name, &message);
                self.connect_failed(name.clone(), message);
                self.reconnect_failed(&name, retryable);
                self.reopen_progressed(&name);
            }
            Internal::KeyringProbed { available } => self.emit(Event::KeyringStatus { available }),
            Internal::DataKeyFound { found, start_over } => self.data_key_found(found, start_over),
            Internal::LocalDataSealed { problems } => self.local_data_sealed(problems),
            Internal::AuditVerified(status) => self.emit(Event::AuditVerified(status)),
            Internal::AuditRead { records, status } => self.emit(Event::AuditRead { records, status }),
            Internal::ChangeAuditRead { records, status } => self.emit(Event::ChangeAudit { records, status }),
            Internal::PlanAuditRead { records, status } => self.emit(Event::PlanAudit { records, status }),
            // progress is frequent and changes nothing the other features look at
            Internal::Feature(envelope) if is_progress(&envelope) => {
                self.with_transfers(|t, cx| {
                    t.handle_command(cx, envelope);
                    t.after_command(cx);
                });
                return;
            }
            Internal::Feature(envelope) => self.route_to_feature(envelope),
            Internal::Desk(action) => self.desk_action(action),
            Internal::SnippetRan { run, connection, outcome } => self.snippet_ran(run, connection, outcome),
            Internal::ToolFinished { call, generation, outcome } => self.tool_finished(call, generation, outcome),
            Internal::AgentReady { agent, generation, provider } => self.agent_ready(agent, generation, provider),
            Internal::AgentEvent { agent, generation, event } => self.agent_event(agent, generation, event),
            Internal::AgentIdle { agent, generation } => self.agent_idle(agent, generation),
            Internal::AgentAsked { agent, generation, question, reply } => {
                self.agent_asked(agent, generation, question, reply)
            }
            Internal::AgentCardExpired { agent, card } => self.agent_card_expired(agent, card),
            Internal::ContainerFiles { parent, name, fs } => self.container_files_ready(parent, name, fs),
            Internal::SessionHealth { session, healthy } => self.session_health_changed(session, healthy),
            Internal::FolderShown { location, path } => self.remember_folder(location, path),
            Internal::KeyringDone(done) => self.finish_keyring_job(done),
            Internal::PersistFailed { path, message, tag } => self.persist_failed(path, message, tag),
            Internal::TaskPanicked { name, scope, message } => self.recover_from_panic(name, scope, &message),
            #[cfg(feature = "update")]
            Internal::UpdateCheckDue => self.update_check_due(),
            #[cfg(feature = "update")]
            Internal::UpdateChecked { manual, result } => self.update_checked(manual, result),
            #[cfg(feature = "update")]
            Internal::UpdateProgress { version, downloaded, total } => {
                self.emit(Event::Update(crate::update::UpdateState::Downloading { version, downloaded, total }))
            }
            #[cfg(feature = "update")]
            Internal::UpdateStaged { manual, version, result } => self.update_staged(manual, version, result),
        }
        self.after_command();
    }

    fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }

    pub(crate) fn publish_connection_state(&self, name: &str, state: ConnectionState) {
        self.emit(Event::ConnectionState { name: name.to_string(), state });
    }

    #[track_caller]
    pub(crate) fn connect_failed(&self, name: String, message: impl Into<Message>) {
        let message = message.into();
        let severity = if message == crate::connection_cancelled() { Severity::Info } else { Severity::Error };
        self.reporter.log(severity, &message.to_string());
        self.publish_connection_state(&name, ConnectionState::Disconnected);
        self.emit(Event::ConnectFailed { name, message });
    }

    #[track_caller]
    pub(crate) fn profile_rejected(&self, field: Option<&'static str>, message: impl Into<String>) {
        let message = message.into();
        self.reporter.log(Severity::Warning, &message);
        self.emit(Event::ProfileRejected { field, message });
    }

    #[track_caller]
    pub(crate) fn report(&self, severity: Severity, message: impl Into<Message>) {
        self.reporter.report(severity, message);
    }

    pub(crate) fn now(&self) -> chrono::DateTime<chrono::Utc> {
        (self.host.clock)()
    }

    pub(crate) fn persist_failed(&mut self, path: PathBuf, message: String, tag: u64) {
        if path == self.last_used.store.path() {
            self.last_used_write_failed(message);
        } else {
            self.history_write_failed(message, tag);
        }
    }

    pub(crate) fn announce(&self, severity: Severity, message: impl Into<Message>) {
        self.reporter.show(severity, message);
    }

    pub(crate) fn info(&self, message: impl Into<Message>) {
        self.emit(Event::Notice { severity: Severity::Info, message: message.into() });
    }
}

fn is_progress(envelope: &porthmos_kernel::Envelope) -> bool {
    matches!(envelope.payload::<TransferEvent>(), Some(TransferEvent::Progress { .. }))
}

#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod edit_tests;

#[cfg(test)]
mod transfer_tests;
