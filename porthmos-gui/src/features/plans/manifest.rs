//! The manifest repository on the Plans page: the plan of its last commit, and changes to it as commits, each
//! shown as a diff before it is made.

use std::collections::BTreeSet;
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
    ImageApp(String),
    Image(String),
    ChangeImage,
    Name(String),
    NewImage(String),
    On(String, bool),
    Ports(String),
    AddApp,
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
    /// The app whose image is being changed, and the image typed for it.
    image_app: Option<String>,
    image: String,
    /// The new app's form.
    name: String,
    new_image: String,
    on: BTreeSet<String>,
    ports: String,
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
            image_app: None,
            image: String::new(),
            name: String::new(),
            new_image: String::new(),
            on: BTreeSet::new(),
            ports: String::new(),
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
                self.image_app = None;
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
            Message::ImageApp(name) => self.image_app = Some(name),
            Message::Image(image) => self.image = image,
            Message::Name(name) => self.name = name,
            Message::NewImage(image) => self.new_image = image,
            Message::On(host, true) => {
                self.on.insert(host);
            }
            Message::On(host, false) => {
                self.on.remove(&host);
            }
            Message::Ports(ports) => self.ports = ports,
            Message::ChangeImage => {
                if let Some(change) = self.image_change() {
                    return (self.prepare(change), None);
                }
            }
            Message::AddApp => {
                if let Some(change) = self.new_app() {
                    return (self.prepare(change), None);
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
        match change {
            Change::AddRoute { .. } => self.host.clear(),
            Change::ChangeImage { .. } => self.image.clear(),
            Change::AddApp { .. } => {
                self.name.clear();
                self.new_image.clear();
                self.on.clear();
                self.ports.clear();
            }
            Change::RemoveRoute { .. } | Change::RemoveApp { .. } => {}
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
        for chosen in [&mut self.app, &mut self.image_app] {
            if chosen.as_ref().is_none_or(|name| apps.is_none_or(|apps| !apps.contains_key(name))) {
                *chosen = apps.and_then(|apps| apps.keys().next().cloned());
            }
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

    pub(crate) fn image_change(&self) -> Option<Change> {
        let image = self.image.trim();
        if self.busy || image.is_empty() {
            return None;
        }
        let (environment, app) = (self.environment.clone()?, self.image_app.clone()?);
        Some(Change::ChangeImage { environment, app, image: image.to_string() })
    }

    pub(crate) fn new_app(&self) -> Option<Change> {
        let (app, image) = (self.name.trim(), self.new_image.trim());
        if self.busy || app.is_empty() || image.is_empty() || self.on.is_empty() {
            return None;
        }
        let environment = self.environment.clone()?;
        let hosts = self.on.iter().cloned().collect();
        let ports = manifest::ports(&self.ports)?;
        Some(Change::AddApp { environment, app: app.to_string(), image: image.to_string(), hosts, ports })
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
            let apps = environment.apps.iter().map(move |(app_name, app)| {
                let hosts = app.hosts.join(", ");
                let remove = Change::RemoveApp { environment: name.clone(), app: app_name.clone() };
                (words("app", &[("name", app_name), ("image", &app.image), ("hosts", &hosts)]), Some(remove))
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
        Problem::AppExists => word("app_exists"),
        Problem::HasRoutes(hosts) => words("has_routes", &[("routes", &hosts.join(", "))]),
        Problem::Unchanged => word("unchanged"),
        Problem::ReservedPort(port) => words("reserved_port", &[("port", &port.to_string())]),
        Problem::LineEndings => word("line_endings"),
        Problem::ByHand => word("by_hand"),
        Problem::Other(said) => words("failed", &[("why", said)]),
    }
}

/// What committing the draft leads to, once it is pushed.
fn consequence(draft: &Draft) -> String {
    let hosts = draft.hosts.join(", ");
    match &draft.change {
        Change::AddRoute { .. } => word("add_route_effect"),
        Change::RemoveRoute { host, environment } => {
            words("remove_route_effect", &[("host", host), ("environment", environment)])
        }
        Change::AddApp { app, .. } => words("add_app_effect", &[("app", app), ("hosts", &hosts)]),
        Change::ChangeImage { app, .. } => words("image_effect", &[("app", app), ("hosts", &hosts)]),
        Change::RemoveApp { app, .. } => words("remove_app_effect", &[("app", app), ("hosts", &hosts)]),
    }
}

/// Whether the change takes something away.
fn removes(change: &Change) -> bool {
    matches!(change, Change::RemoveRoute { .. } | Change::RemoveApp { .. })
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
        wrapped_label(consequence(draft), palette.fg),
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

fn input<'a>(
    placeholder: &str, value: &str, change: fn(String) -> Message, submit: Message, palette: &Palette,
) -> Element<'a, Message> {
    text_input(placeholder, value)
        .style(crate::view::input::style(palette))
        .on_input(change)
        .on_submit(submit)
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

fn tick<'a>(title: String, on: bool, change: impl Fn(bool) -> Message + 'a, palette: &Palette) -> Element<'a, Message> {
    checkbox(on).label(title).on_toggle(change).style(crate::view::checkbox::style(palette)).text_size(13.0).into()
}

/// A form's button: disabled until `change` is complete.
fn submit<'a>(
    repository: &Repository, title: &str, ready: bool, press: Message, palette: &Palette,
) -> Element<'a, Message> {
    let title = if repository.busy { word("working") } else { word(title) };
    text_button(&title, ready.then_some(press), Look::Normal, palette)
}

fn route_form<'a>(repository: &Repository, apps: Vec<String>, palette: &Palette) -> Element<'a, Message> {
    let port = input("8080", &repository.port, Message::Port, Message::Add, palette);
    let host = input("shop.example.com", &repository.host, Message::Host, Message::Add, palette);
    column![
        bold_label(word("new_route"), palette.fg_bright),
        field(tr("App"), choose(apps, repository.app.clone(), Message::App, palette), palette),
        field(tr("Host name"), host, palette),
        field(tr("Port"), port, palette),
        tick(word("https"), repository.https, Message::Https, palette),
        submit(repository, "add", repository.route().is_some(), Message::Add, palette),
    ]
    .spacing(SM)
    .into()
}

fn image_form<'a>(repository: &Repository, apps: Vec<String>, palette: &Palette) -> Element<'a, Message> {
    let image = input("nginx:1.27", &repository.image, Message::Image, Message::ChangeImage, palette);
    let ready = repository.image_change().is_some();
    column![
        bold_label(word("change_image"), palette.fg_bright),
        field(tr("App"), choose(apps, repository.image_app.clone(), Message::ImageApp, palette), palette),
        field(word("image"), image, palette),
        submit(repository, "set_image", ready, Message::ChangeImage, palette),
    ]
    .spacing(SM)
    .into()
}

fn app_form<'a>(repository: &Repository, hosts: &[String], palette: &Palette) -> Element<'a, Message> {
    let name = input("web", &repository.name, Message::Name, Message::AddApp, palette);
    let image = input("nginx:1.27", &repository.new_image, Message::NewImage, Message::AddApp, palette);
    let ports = input("8080, 9000:80", &repository.ports, Message::Ports, Message::AddApp, palette);
    let mut form =
        column![bold_label(word("new_app"), palette.fg_bright), wrapped_label(word("new_app_intro"), palette.fg_dim),]
            .spacing(SM);
    if hosts.is_empty() {
        return form.push(wrapped_label(word("no_hosts"), palette.fg_dim)).into();
    }
    let ticks = column(hosts.iter().map(|host| {
        let chosen = host.clone();
        let change = move |on| Message::On(chosen.clone(), on);
        tick(host.clone(), repository.on.contains(host), change, palette)
    }))
    .spacing(XS);
    form = form
        .push(field(tr("Name"), name, palette))
        .push(field(word("image"), image, palette))
        .push(field(word("servers"), ticks, palette))
        .push(field(word("ports"), ports, palette));
    if manifest::ports(&repository.ports).is_none() {
        form = form.push(wrapped_label(word("bad_ports"), palette.err));
    }
    form.push(submit(repository, "add_app", repository.new_app().is_some(), Message::AddApp, palette)).into()
}

fn forms<'a>(repository: &Repository, manifest: &Manifest, palette: &Palette) -> Element<'a, Message> {
    let environments: Vec<String> = manifest.environments.keys().cloned().collect();
    let environment = repository.environment.as_ref().and_then(|name| manifest.environments.get(name));
    let apps: Vec<String> = environment.map(|found| found.apps.keys().cloned().collect()).unwrap_or_default();
    let choice = choose(environments, repository.environment.clone(), Message::Environment, palette);
    let mut forms = column![field(tr("Environment"), choice, palette)].spacing(MD);
    forms = if apps.is_empty() {
        forms.push(wrapped_label(word("no_apps"), palette.fg_dim))
    } else {
        forms.push(route_form(repository, apps.clone(), palette)).push(image_form(repository, apps, palette))
    };
    forms.push(app_form(repository, &manifest.hosts, palette)).into()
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
    column![page, forms(repository, &snapshot.manifest, palette)].spacing(MD).into()
}
