//! The manifest repository on the Plans page: the plan of its last commit, and changes to it as commits, each
//! shown as a diff before it is made.

use std::num::NonZeroU16;
use std::path::PathBuf;

use iced::widget::{checkbox, column, pick_list, row, scrollable, text, text_input};
use iced::{Element, Length, Task, alignment};
use porthmos_core::i18n::{self, label as tr};
use porthmos_feature_plans::manifest::{self, Change, Draft, Manifest, Problem, Snapshot, Tls};
use porthmos_ui::spacing::{MD, SM, XS};
use porthmos_ui::{MONO, SANS};

use crate::features::{Enter, ModalContent};
use crate::theme::Palette;
use crate::view::button::{Look, compact_button, text_button};
use crate::view::{bold_label, label, wrapped_label};

const LABEL_WIDTH: f32 = 100.0;
const COMMIT_CHARS: usize = 12;
const DIALOG_WIDTH: f32 = 640.0;
const DIFF_HEIGHT: f32 = 240.0;

#[derive(Debug, Clone)]
pub enum Message {
    Browse,
    /// The chosen folder; `None` when the dialog was closed.
    Picked(Option<PathBuf>),
    /// The answer to reading or changing the repository at this path.
    Loaded(PathBuf, Result<Box<Snapshot>, Problem>),
    /// A change was worked out, to be shown before it is made.
    Prepared(PathBuf, Result<Box<Draft>, Problem>),
    Committed(PathBuf, Change, Result<Box<Snapshot>, Problem>),
    Environment(String),
    App(String),
    Host(String),
    Port(String),
    Https(bool),
    Add,
    /// A removal button of the plan.
    Ask(Change),
}

#[derive(Debug)]
pub struct Repository {
    pub(crate) path: Option<PathBuf>,
    pub(crate) snapshot: Option<Box<Snapshot>>,
    pub(crate) problem: Option<Problem>,
    environment: Option<String>,
    app: Option<String>,
    pub(crate) host: String,
    pub(crate) port: String,
    https: bool,
    /// A change is being worked out or committed.
    pub(crate) busy: bool,
}

impl Default for Repository {
    fn default() -> Self {
        Self {
            path: None,
            snapshot: None,
            problem: None,
            environment: None,
            app: None,
            host: String::new(),
            port: String::new(),
            https: true,
            busy: false,
        }
    }
}

/// What the form would add, once it is complete.
#[derive(Debug, PartialEq, Eq)]
pub struct NewRoute {
    pub environment: String,
    pub host: String,
    pub app: String,
    pub port: NonZeroU16,
    pub tls: Tls,
}

impl Repository {
    /// Reads the last commit again; the person may have committed by hand since.
    pub fn reload(&self) -> Task<Message> {
        let Some(path) = self.path.clone() else {
            return Task::none();
        };
        Task::perform(async move { (manifest::read(&path), path) }, |(read, path)| {
            Message::Loaded(path, read.map(Box::new))
        })
    }

    /// The second value is a change to show in a dialog before it is committed.
    pub fn update(&mut self, message: Message) -> (Task<Message>, Option<Box<Draft>>) {
        match message {
            Message::Browse => {
                let pick =
                    async { rfd::AsyncFileDialog::new().pick_folder().await.map(|folder| folder.path().to_path_buf()) };
                return (Task::perform(pick, Message::Picked), None);
            }
            Message::Picked(Some(path)) if !self.busy => {
                *self = Repository { path: Some(path), ..Repository::default() };
                return (self.reload(), None);
            }
            Message::Picked(_) => {}
            // An answer about a folder that is no longer chosen is dropped, here and below.
            Message::Loaded(path, answer) if self.path.as_ref() == Some(&path) => self.show(answer),
            Message::Committed(path, change, answer) if self.path.as_ref() == Some(&path) => {
                self.busy = false;
                if answer.is_ok() {
                    self.clear(&change);
                }
                self.show(answer);
            }
            Message::Prepared(path, answer) if self.path.as_ref() == Some(&path) => {
                self.busy = false;
                match answer {
                    Ok(draft) => {
                        self.problem = None;
                        return (Task::none(), Some(draft));
                    }
                    Err(problem) => self.problem = Some(problem),
                }
            }
            Message::Loaded(..) | Message::Committed(..) | Message::Prepared(..) => {}
            Message::Environment(name) => {
                self.environment = Some(name);
                self.app = None;
                self.select();
            }
            Message::App(name) => self.app = Some(name),
            Message::Host(host) => self.host = host,
            Message::Port(port) => self.port = port,
            Message::Https(https) => self.https = https,
            Message::Add => {
                if let Some(NewRoute { environment, host, app, port, tls }) = self.route() {
                    return (self.prepare(Change::AddRoute { environment, host, app, port, tls }), None);
                }
            }
            Message::Ask(change) if !self.busy => return (self.prepare(change), None),
            Message::Ask(_) => {}
        }
        (Task::none(), None)
    }

    fn show(&mut self, answer: Result<Box<Snapshot>, Problem>) {
        match answer {
            Ok(snapshot) => {
                self.snapshot = Some(snapshot);
                self.problem = None;
                self.select();
            }
            Err(problem) => self.problem = Some(problem),
        }
    }

    /// Empties the form whose change was committed.
    fn clear(&mut self, change: &Change) {
        if matches!(change, Change::AddRoute { .. }) {
            self.host.clear();
        }
    }

    fn prepare(&mut self, change: Change) -> Task<Message> {
        let Some(path) = self.path.clone() else {
            return Task::none();
        };
        self.busy = true;
        Task::perform(async move { (manifest::prepare(&path, change), path) }, |(draft, path)| {
            Message::Prepared(path, draft.map(Box::new))
        })
    }

    /// The person saw the diff and accepted it.
    pub fn commit(&mut self, draft: Box<Draft>) -> Task<Message> {
        let Some(path) = self.path.clone() else {
            return Task::none();
        };
        self.busy = true;
        Task::perform(async move { (manifest::commit(&path, &draft), draft.change, path) }, |(done, change, path)| {
            Message::Committed(path, change, done.map(Box::new))
        })
    }

    /// Keeps the chosen environment and app among those of the snapshot, preferring one that has an app.
    fn select(&mut self) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let environments = &snapshot.manifest.environments;
        if self.environment.as_ref().is_none_or(|name| !environments.contains_key(name)) {
            let with_apps = environments.iter().find(|(_, environment)| !environment.apps.is_empty());
            self.environment = with_apps.or_else(|| environments.iter().next()).map(|(name, _)| name.clone());
        }
        let apps = self.environment.as_ref().and_then(|name| environments.get(name)).map(|found| &found.apps);
        if self.app.as_ref().is_none_or(|name| apps.is_none_or(|apps| !apps.contains_key(name))) {
            self.app = apps.and_then(|apps| apps.keys().next().cloned());
        }
    }

    pub(crate) fn route(&self) -> Option<NewRoute> {
        let host = self.host.trim();
        if self.busy || host.is_empty() {
            return None;
        }
        Some(NewRoute {
            environment: self.environment.clone()?,
            host: host.to_string(),
            app: self.app.clone()?,
            port: self.port.trim().parse().ok()?,
            tls: if self.https { Tls::Auto } else { Tls::Off },
        })
    }
}

fn words(key: &str, values: &[(&str, &str)]) -> String {
    i18n::text_with(&format!("gui.manifest.{key}"), values)
}

fn word(key: &str) -> String {
    words(key, &[])
}

/// One line of the plan, and what its button removes.
pub type Line = (String, Option<Change>);

/// The plan as lines, one list per environment, in the manifest's own (sorted) order.
pub fn lines(manifest: &Manifest) -> Vec<(&str, Vec<Line>)> {
    let environments = manifest.environments.iter();
    environments
        .map(|(name, environment)| {
            let blueprints = environment.blueprints.iter().map(|(name, blueprint)| {
                let version = blueprint.version.to_string();
                let hosts = blueprint.hosts.join(", ");
                (words("blueprint", &[("name", name), ("version", &version), ("hosts", &hosts)]), None)
            });
            let apps = environment.apps.iter().map(|(name, app)| {
                let hosts = app.hosts.join(", ");
                (words("app", &[("name", name), ("image", &app.image), ("hosts", &hosts)]), None)
            });
            let routes = environment.routes.iter().map(move |(host, route)| {
                let port = route.port.to_string();
                let key = match route.tls {
                    Tls::Auto => "route_https",
                    Tls::Off => "route_http",
                };
                let remove = Change::RemoveRoute { environment: name.clone(), host: host.clone() };
                (words(key, &[("host", host), ("app", &route.app), ("port", &port)]), Some(remove))
            });
            (name.as_str(), blueprints.chain(apps).chain(routes).collect())
        })
        .collect()
}

fn problem_text(problem: &Problem) -> String {
    match problem {
        Problem::NotARepository => word("not_a_repository"),
        Problem::Detached => word("detached"),
        Problem::Uncommitted => word("uncommitted"),
        Problem::Moved => word("moved"),
        Problem::RouteExists => word("route_exists"),
        Problem::LineEndings => word("line_endings"),
        Problem::ByHand => word("by_hand"),
        Problem::Other(said) => words("failed", &[("why", said)]),
    }
}

/// What committing `change` leads to, once it is pushed.
fn consequence(change: &Change) -> String {
    match change {
        Change::AddRoute { .. } => word("add_route_effect"),
        Change::RemoveRoute { host, environment } => {
            words("remove_route_effect", &[("host", host), ("environment", environment)])
        }
    }
}

/// Whether the change takes something away.
fn removes(change: &Change) -> bool {
    matches!(change, Change::RemoveRoute { .. })
}

pub fn enter(draft: &Draft) -> Enter {
    if removes(&draft.change) { Enter::Declines } else { Enter::Accepts }
}

/// One line of a diff; its first character says what happened to it, the colour only repeats that.
fn diff_line<'a>(line: &'a str, palette: &Palette) -> Element<'a, Message> {
    let color = match line.chars().next() {
        Some('+') => palette.ok,
        Some('-') => palette.err,
        Some('@') => palette.fg_dim,
        _ => palette.fg,
    };
    let line = text(line).font(MONO).size(porthmos_ui::text::BODY).color(color);
    line.wrapping(text::Wrapping::WordOrGlyph).width(Length::Fill).into()
}

/// The dialog that shows a change before it is committed.
pub fn confirm<'a>(draft: &'a Draft, palette: &Palette) -> ModalContent<'a, Message> {
    let lines = column(draft.diff.lines().map(|line| diff_line(line, palette)));
    let diff = scrollable(lines.padding(SM)).style(crate::view::scroll::style(palette));
    let body = column![
        wrapped_label(consequence(&draft.change), palette.fg),
        wrapped_label(words("commits", &[("file", &draft.file), ("message", &draft.message)]), palette.fg_dim),
        iced::widget::container(diff).max_height(DIFF_HEIGHT),
    ]
    .spacing(MD);
    ModalContent {
        title: word("confirm_title"),
        body: body.into(),
        accept: word("confirm"),
        cancel: tr("Cancel"),
        cautious: removes(&draft.change),
        width: DIALOG_WIDTH,
    }
}

fn field<'a>(name: String, body: impl Into<Element<'a, Message>>, palette: &Palette) -> Element<'a, Message> {
    row![label(name, palette.fg_dim).width(Length::Fixed(LABEL_WIDTH)), body.into()]
        .spacing(SM)
        .align_y(alignment::Vertical::Center)
        .into()
}

fn input<'a>(placeholder: &str, value: &str, change: fn(String) -> Message, palette: &Palette) -> Element<'a, Message> {
    text_input(placeholder, value)
        .style(crate::view::input::style(palette))
        .on_input(change)
        .on_submit(Message::Add)
        .size(porthmos_ui::text::BODY)
        .font(SANS)
        .into()
}

fn choose<'a>(
    options: Vec<String>, chosen: Option<String>, change: fn(String) -> Message, palette: &Palette,
) -> Element<'a, Message> {
    pick_list(options, chosen, change)
        .style(crate::view::dropdown::style(palette))
        .menu_style(crate::view::dropdown::menu_style(palette))
        .text_size(porthmos_ui::text::BODY)
        .into()
}

fn form<'a>(repository: &Repository, manifest: &Manifest, palette: &Palette) -> Element<'a, Message> {
    let environments: Vec<String> = manifest.environments.keys().cloned().collect();
    let environment = repository.environment.as_ref().and_then(|name| manifest.environments.get(name));
    let apps: Vec<String> = environment.map(|found| found.apps.keys().cloned().collect()).unwrap_or_default();
    let mut form = column![
        bold_label(word("new_route"), palette.fg_bright),
        field(
            tr("Environment"),
            choose(environments, repository.environment.clone(), Message::Environment, palette),
            palette
        ),
    ]
    .spacing(SM);
    if apps.is_empty() {
        return form.push(wrapped_label(word("no_apps"), palette.fg_dim)).into();
    }
    let https = checkbox(repository.https)
        .label(word("https"))
        .on_toggle(Message::Https)
        .style(crate::view::checkbox::style(palette))
        .text_size(13.0);
    let add = repository.route().map(|_| Message::Add);
    let title = if repository.busy { word("working") } else { word("add") };
    form = form
        .push(field(tr("App"), choose(apps, repository.app.clone(), Message::App, palette), palette))
        .push(field(tr("Host name"), input("shop.example.com", &repository.host, Message::Host, palette), palette))
        .push(field(tr("Port"), input("8080", &repository.port, Message::Port, palette), palette))
        .push(https)
        .push(text_button(&title, add, Look::Normal, palette));
    form.into()
}

pub fn view<'a>(repository: &'a Repository, palette: &Palette) -> Element<'a, Message> {
    let title = if repository.path.is_some() { word("other") } else { word("open") };
    let mut page = column![
        bold_label(word("title"), palette.fg_bright),
        wrapped_label(word("intro"), palette.fg),
        text_button(&title, (!repository.busy).then_some(Message::Browse), Look::Normal, palette),
    ]
    .spacing(SM);
    if let Some(path) = &repository.path {
        page = page.push(wrapped_label(path.display().to_string(), palette.fg_dim));
    }
    if let Some(problem) = &repository.problem {
        page = page.push(wrapped_label(problem_text(problem), palette.err));
    }
    let Some(snapshot) = &repository.snapshot else {
        return page.into();
    };
    let short = snapshot.commit.get(..COMMIT_CHARS).unwrap_or(&snapshot.commit);
    page = page.push(label(words("plan_of", &[("commit", short)]), palette.fg));
    for (name, lines) in lines(&snapshot.manifest) {
        let mut environment = column![bold_label(name.to_string(), palette.fg_bright)].spacing(XS);
        if lines.is_empty() {
            environment = environment.push(label(word("empty"), palette.fg_dim));
        }
        for (line, remove) in lines {
            let line = wrapped_label(line, palette.fg).width(Length::Fill);
            environment = match remove {
                Some(change) => {
                    let press = (!repository.busy).then_some(Message::Ask(change));
                    let button = compact_button(&tr("Remove"), press, palette);
                    environment.push(row![line, button].spacing(SM).align_y(alignment::Vertical::Center))
                }
                None => environment.push(line),
            };
        }
        page = page.push(environment);
    }
    column![page, form(repository, &snapshot.manifest, palette)].spacing(MD).into()
}
