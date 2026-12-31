//! The manifest repository on the Plans page: the plan of its last commit, and new routes as commits.

use std::num::NonZeroU16;
use std::path::PathBuf;

use iced::widget::{checkbox, column, pick_list, row, text_input};
use iced::{Element, Length, Task, alignment};
use porthmos_core::i18n::{self, label as tr};
use porthmos_feature_plans::manifest::{self, Manifest, Problem, Snapshot, Tls};
use porthmos_ui::SANS;
use porthmos_ui::spacing::{MD, SM, XS};

use crate::theme::Palette;
use crate::view::button::{Look, text_button};
use crate::view::{bold_label, label, wrapped_label};

const LABEL_WIDTH: f32 = 100.0;
const COMMIT_CHARS: usize = 12;

#[derive(Debug, Clone)]
pub enum Message {
    Browse,
    /// The chosen folder; `None` when the dialog was closed.
    Picked(Option<PathBuf>),
    /// The answer to reading or changing the repository at this path.
    Loaded(PathBuf, Result<Box<Snapshot>, Problem>),
    Environment(String),
    App(String),
    Host(String),
    Port(String),
    Https(bool),
    Add,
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
    /// A commit is being made.
    pub(crate) adding: bool,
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
            adding: false,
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

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Browse => {
                return Task::perform(
                    async { rfd::AsyncFileDialog::new().pick_folder().await.map(|folder| folder.path().to_path_buf()) },
                    Message::Picked,
                );
            }
            Message::Picked(Some(path)) if !self.adding => {
                *self = Repository { path: Some(path), ..Repository::default() };
                return self.reload();
            }
            Message::Picked(_) => {}
            // An answer about a folder that is no longer chosen is dropped.
            Message::Loaded(path, answer) if self.path.as_ref() == Some(&path) => {
                let added = std::mem::take(&mut self.adding);
                match answer {
                    Ok(snapshot) => {
                        self.snapshot = Some(snapshot);
                        self.problem = None;
                        if added {
                            self.host.clear();
                        }
                        self.select();
                    }
                    Err(problem) => self.problem = Some(problem),
                }
            }
            Message::Loaded(..) => {}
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
                let (Some(route), Some(path)) = (self.route(), self.path.clone()) else {
                    return Task::none();
                };
                self.adding = true;
                return Task::perform(
                    async move {
                        let NewRoute { environment, host, app, port, tls } = route;
                        let added = manifest::add_route(&path, &environment, &host, &app, port, tls);
                        (added, path)
                    },
                    |(added, path)| Message::Loaded(path, added.map(Box::new)),
                );
            }
        }
        Task::none()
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
        if self.adding || host.is_empty() {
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

/// The plan as lines, one list per environment, in the manifest's own (sorted) order.
pub fn lines(manifest: &Manifest) -> Vec<(&str, Vec<String>)> {
    let environments = manifest.environments.iter();
    environments
        .map(|(name, environment)| {
            let blueprints = environment.blueprints.iter().map(|(name, blueprint)| {
                let version = blueprint.version.to_string();
                let hosts = blueprint.hosts.join(", ");
                words("blueprint", &[("name", name), ("version", &version), ("hosts", &hosts)])
            });
            let apps = environment.apps.iter().map(|(name, app)| {
                let hosts = app.hosts.join(", ");
                words("app", &[("name", name), ("image", &app.image), ("hosts", &hosts)])
            });
            let routes = environment.routes.iter().map(|(host, route)| {
                let port = route.port.to_string();
                let key = match route.tls {
                    Tls::Auto => "route_https",
                    Tls::Off => "route_http",
                };
                words(key, &[("host", host), ("app", &route.app), ("port", &port)])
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
        Problem::RouteExists => word("route_exists"),
        Problem::Other(said) => words("failed", &[("why", said)]),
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
    let title = if repository.adding { word("adding") } else { word("add") };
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
        text_button(&title, (!repository.adding).then_some(Message::Browse), Look::Normal, palette),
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
        for line in lines {
            environment = environment.push(wrapped_label(line, palette.fg));
        }
        page = page.push(environment);
    }
    column![page, form(repository, &snapshot.manifest, palette)].spacing(MD).into()
}
