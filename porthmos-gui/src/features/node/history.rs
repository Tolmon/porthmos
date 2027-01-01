//! The history half of the Node page: CPU, memory and network of the server and of one container.

use chrono::Local;
use iced::widget::{column, container, pick_list, row, space};
use iced::{Color, Element, Length, alignment};
use porthmos_core::i18n::label as tr;
use porthmos_core::size_text;
use porthmos_feature_node::{Figures, History, Range};
use porthmos_ui::chart::{Chart, Line, chart};
use porthmos_ui::spacing::{MD, SM, XS};

use super::view::{VERSION_CELLS, word, words};
use super::{Message, NodePage};
use crate::theme::Palette;
use crate::view::button::{Look, text_button};
use crate::view::format::{self, rate_text};
use crate::view::text_fit::fit;
use crate::view::{bold_label, label, wrapped_label};

const NAME_CELLS: usize = 48;
const SWATCH: f32 = 8.0;
/// Below this the labels of a network chart would be fractions of a kilobyte.
const LEAST_BYTES: u64 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Percent,
    Bytes,
    Rate,
}

impl Unit {
    pub fn text(self, value: f64) -> String {
        match self {
            Unit::Percent => format!("{value:.0} %"),
            // A float saturates into an integer, so a huge or negative one is safe.
            Unit::Bytes => size_text(value as u64),
            Unit::Rate => rate_text(value as u64),
        }
    }

    /// A round value at or above `peak`, for the top of the chart.
    pub fn top(self, peak: f64) -> f64 {
        match self {
            Unit::Percent => {
                let scale = 10f64.powf(peak.max(10.0).log10().floor());
                [1.0, 2.0, 5.0, 10.0].into_iter().map(|step| step * scale).find(|&top| top >= peak).unwrap_or(peak)
            }
            Unit::Bytes | Unit::Rate => {
                (peak as u64).max(LEAST_BYTES).checked_next_power_of_two().map_or(peak, |top| top as f64)
            }
        }
    }
}

/// One line of a chart before it has a colour. `name` is empty where the chart has one line only.
#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    pub name: String,
    pub points: Vec<(f64, f64)>,
}

fn trace<T>(name: String, all: &[T], at: impl Fn(&T) -> u64, value: impl Fn(&T) -> Option<f64>) -> Trace {
    Trace { name, points: all.iter().filter_map(|one| Some((at(one) as f64, value(one)?))).collect() }
}

/// What one chart shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub title: &'static str,
    pub unit: Unit,
    /// The top of the axis when it is known, such as all the memory there is.
    pub top: Option<f64>,
    pub traces: Vec<Trace>,
}

impl Panel {
    fn peak(&self) -> f64 {
        self.traces.iter().flat_map(|trace| &trace.points).map(|point| point.1).fold(0.0, f64::max)
    }

    /// The latest and the highest value of each line, so the chart is not the only way to read it.
    pub fn summary(&self, trace: &Trace) -> Option<String> {
        let latest = trace.points.last()?.1;
        let peak = trace.points.iter().map(|point| point.1).fold(0.0, f64::max);
        let values = [("latest", self.unit.text(latest)), ("peak", self.unit.text(peak))];
        let values: Vec<(&str, &str)> = values.iter().map(|(name, value)| (*name, value.as_str())).collect();
        let summary = words("figures", &values);
        Some(if trace.name.is_empty() { summary } else { format!("{}: {summary}", trace.name) })
    }
}

fn traffic<T>(all: &[T], at: fn(&T) -> u64, rates: fn(&T) -> (Option<u64>, Option<u64>)) -> Panel {
    let received = trace(word("received"), all, at, |one| rates(one).0.map(|rate| rate as f64));
    let sent = trace(word("sent"), all, at, |one| rates(one).1.map(|rate| rate as f64));
    Panel { title: "network", unit: Unit::Rate, top: None, traces: vec![received, sent] }
}

pub fn server_panels(figures: &Figures) -> [Panel; 3] {
    let points = &figures.points;
    let line = |name: String, value: fn(&porthmos_feature_node::Point) -> Option<f64>| {
        trace(name, points, |point| point.at, value)
    };
    let total = points.iter().filter_map(|point| point.memory_total).max().map(|total| total as f64);
    [
        Panel {
            title: "cpu",
            unit: Unit::Percent,
            top: Some(100.0),
            traces: vec![line(String::new(), |point| point.cpu_percent.map(f64::from))],
        },
        Panel {
            title: "memory",
            unit: Unit::Bytes,
            top: total,
            traces: vec![line(String::new(), |point| point.memory_used.map(|used| used as f64))],
        },
        traffic(points, |point| point.at, |point| (point.received, point.sent)),
    ]
}

pub fn container_panels(figures: &Figures, name: &str) -> [Panel; 3] {
    let used = figures.containers.get(name).map(Vec::as_slice).unwrap_or_default();
    [
        Panel {
            title: "container_cpu",
            unit: Unit::Percent,
            top: None,
            // A thousand millicores are all of one CPU.
            traces: vec![trace(
                String::new(),
                used,
                |one| one.at,
                |one| one.cpu_millicores.map(|m| f64::from(m) / 10.0),
            )],
        },
        Panel {
            title: "memory",
            unit: Unit::Bytes,
            top: None,
            traces: vec![trace(String::new(), used, |one| one.at, |one| one.memory_bytes.map(|b| b as f64))],
        },
        traffic(used, |one| one.at, |one| (one.received, one.sent)),
    ]
}

/// The chosen container while the figures still have it, else the first.
pub fn shown_container<'a>(figures: &'a Figures, chosen: Option<&str>) -> Option<&'a str> {
    let found = chosen.and_then(|name| figures.containers.get_key_value(name));
    found.or_else(|| figures.containers.first_key_value()).map(|(name, _)| name.as_str())
}

/// An entry of the container list: the name as Docker gave it, and as it is safe to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub name: String,
    shown: String,
}

impl Choice {
    fn new(name: &str) -> Self {
        Self { name: name.to_string(), shown: fit(name, NAME_CELLS) }
    }
}

impl std::fmt::Display for Choice {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.shown)
    }
}

pub fn range_key(range: Range) -> &'static str {
    match range {
        Range::Hour => "range_hour",
        Range::Day => "range_day",
        Range::Week => "range_week",
        Range::Year => "range_year",
    }
}

fn when(at: f64) -> String {
    format::modified(Some(at as u64 / 1000), &Local)
}

fn drawn<'a>(panel: Panel, figures: &Figures, range: Range, palette: &Palette) -> Element<'a, Message> {
    let colors = [palette.accent, palette.fg_muted];
    let mut shown = column![bold_label(word(panel.title), palette.fg_bright)].spacing(XS);
    if panel.traces.iter().all(|trace| trace.points.is_empty()) {
        return shown.push(wrapped_label(word("nothing_recorded"), palette.fg_dim)).into();
    }
    let named = panel.traces.len() > 1;
    for (trace, color) in panel.traces.iter().zip(colors) {
        let Some(summary) = panel.summary(trace) else { continue };
        let mut line = row![].spacing(SM).align_y(alignment::Vertical::Center);
        if named {
            line = line.push(swatch(color));
        }
        shown = shown.push(line.push(wrapped_label(summary, palette.fg_muted)));
    }
    // A known top, such as all the memory there is, is not rounded up.
    let top = panel.top.unwrap_or_else(|| panel.unit.top(panel.peak()));
    let unit = panel.unit;
    let readout = {
        let traces = panel.traces.clone();
        Box::new(move |x: f64| {
            let values = traces.iter().filter_map(|trace| {
                let value = unit.text(trace.points.iter().find(|point| point.0 == x)?.1);
                Some(if trace.name.is_empty() { value } else { format!("{} {value}", trace.name) })
            });
            format!("{} · {}", when(x), values.collect::<Vec<_>>().join(" · "))
        })
    };
    let lines = panel.traces.into_iter().zip(colors).map(|(trace, color)| Line { color, points: trace.points });
    let plot = Chart {
        lines: lines.collect(),
        span: (figures.from as f64, figures.to as f64),
        top,
        gap: range.step() as f64 * 1.5,
        y_labels: [unit.text(top), unit.text(top / 2.0), unit.text(0.0)],
        x_labels: [when(figures.from as f64), word("now")],
        readout,
    };
    shown.push(chart(plot, palette)).into()
}

fn swatch<'a>(color: Color) -> Element<'a, Message> {
    let style = container::Style { background: Some(color.into()), ..container::Style::default() };
    container(space().width(SWATCH).height(SWATCH)).style(move |_| style).into()
}

fn ranges<'a>(chosen: Range, palette: &Palette) -> Element<'a, Message> {
    let buttons = Range::ALL.into_iter().map(|range| {
        let look = if range == chosen { Look::Chosen } else { Look::Normal };
        text_button(&word(range_key(range)), Some(Message::Range(range)), look, palette)
    });
    row(buttons).spacing(SM).into()
}

fn charts<'a>(page: &NodePage, figures: &Figures, palette: &Palette) -> Element<'a, Message> {
    let mut content = column![].spacing(MD);
    if figures.partial {
        content = content.push(wrapped_label(word("history_partial"), palette.warn));
    }
    for panel in server_panels(figures) {
        content = content.push(drawn(panel, figures, page.range, palette));
    }
    let Some(name) = shown_container(figures, page.container.as_deref()) else {
        return content.push(wrapped_label(word("no_containers"), palette.fg_dim)).into();
    };
    let choices: Vec<Choice> = figures.containers.keys().map(|name| Choice::new(name)).collect();
    let picker = pick_list(choices, Some(Choice::new(name)), |choice: Choice| Message::Container(choice.name))
        .style(crate::view::dropdown::style(palette))
        .menu_style(crate::view::dropdown::menu_style(palette))
        .text_size(porthmos_ui::text::BODY);
    content = content
        .push(row![label(word("container"), palette.fg_dim), picker].spacing(SM).align_y(alignment::Vertical::Center));
    let [cpu, memory, network] = container_panels(figures, name);
    // An older Node and a container without a network of its own look the same here, so both are named.
    let unrecorded = network.traces.iter().all(|trace| trace.points.is_empty());
    for panel in [cpu, memory, network] {
        content = content.push(drawn(panel, figures, page.range, palette));
    }
    if unrecorded {
        content = content.push(wrapped_label(word("container_network"), palette.fg_dim));
    }
    content.into()
}

/// The history of a server whose Node records it.
pub fn view<'a>(page: &NodePage, server: &str, palette: &Palette) -> Element<'a, Message> {
    let body: Element<'a, Message> = match page.history() {
        None => wrapped_label(word("reading"), palette.fg_dim).into(),
        Some(None) => wrapped_label(word("not_connected"), palette.err).into(),
        Some(Some(History::Refused(code))) => {
            let code = fit(code, VERSION_CELLS);
            wrapped_label(words("refused", &[("server", server), ("code", &code)]), palette.err).into()
        }
        Some(Some(History::NoAnswer)) => column![
            wrapped_label(words("history_none", &[("server", server)]), palette.err),
            text_button(&tr("Refresh"), Some(Message::Refresh), Look::Normal, palette),
        ]
        .spacing(SM)
        .into(),
        Some(Some(History::Read(figures))) => charts(page, figures, palette),
    };
    column![ranges(page.range, palette), body].spacing(MD).width(Length::Fill).into()
}
