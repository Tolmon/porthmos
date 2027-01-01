//! The plan page: the choice, the plan with its exact commands, progress, failure and undo.

use iced::widget::{checkbox, column, container, pick_list, progress_bar, row, scrollable, text, text_input};
use iced::{Background, Border, Element, Length, alignment};
use porthmos_core::i18n::{self, label as tr};
use porthmos_core::{AuditRecord, AuditStatus};
use porthmos_feature_plans::cluster::{LIST_NODES, NAME as CLUSTER, READ_TOKEN};
use porthmos_feature_plans::{Node, Phase, PlanState, Problem, Step, StepState};
use porthmos_ui::MONO;
use porthmos_ui::spacing::{LG, MD, SM, XS};

use super::history::{History, Outcome};
use super::manifest;
use super::{BUNDLED, Chosen, Message, Plans};
use crate::theme::Palette;
use crate::view::audit;
use crate::view::button::{Look, compact_button, text_button};
use crate::view::text_fit::fit;
use crate::view::{bold_label, filled, label, scroll, wrapped_label};

pub mod rollout;

const BAR_HEIGHT: f32 = 6.0;
const STATUS_WIDTH: f32 = 140.0;
const NAME_CELLS: usize = 40;
const ADDRESS_WIDTH: f32 = 260.0;

fn words(key: &str, values: &[(&str, &str)]) -> String {
    i18n::text_with(&format!("gui.plans.{key}"), values)
}

fn word(key: &str) -> String {
    words(key, &[])
}

pub fn title(plans: &Plans) -> String {
    match &plans.chosen {
        Some(chosen) => {
            let name = if chosen.is_cluster() { word("k3s_cluster") } else { chosen.parts[0].blueprint.name().into() };
            match chosen.rollout {
                Some(_) => words("rollout_title", &[("name", &name), ("n", &chosen.parts.len().to_string())]),
                None => words("plan_title", &[("name", &name), ("server", chosen.server())]),
            }
        }
        None => word("title"),
    }
}

/// The counts of the plan, under its title.
pub fn summary(plans: &Plans) -> Option<String> {
    let chosen = plans.chosen.as_ref()?;
    // A rollout has the same steps on every server: count them once.
    let steps = match chosen.rollout {
        Some(_) => chosen.parts[0].blueprint.steps(),
        None => &chosen.steps,
    };
    let root = steps.iter().filter(|step| step.root).count();
    let undo = steps.iter().filter(|step| step.reverse.is_some()).count();
    let counts = words(
        "counts",
        &[("steps", &steps.len().to_string()), ("root", &root.to_string()), ("undo", &undo.to_string())],
    );
    let Some(size) = chosen.rollout else {
        return Some(counts);
    };
    let servers = chosen.parts.len();
    let waves = words(
        "rollout_counts",
        &[
            ("servers", &servers.to_string()),
            ("waves", &servers.div_ceil(size).to_string()),
            ("size", &size.to_string()),
        ],
    );
    Some(format!("{counts} \u{b7} {waves}"))
}

/// The steps that changed the server, in the order of the plan.
pub fn changed(state: &PlanState) -> Vec<usize> {
    let steps = state.steps.iter().enumerate();
    steps.filter(|(_, step)| **step == StepState::Changed).map(|(at, _)| at).collect()
}

/// The steps an undo would reverse, last first, and those that cannot be undone.
pub fn undoable(steps: &[Step], state: &PlanState) -> (Vec<usize>, Vec<usize>) {
    let (mut can, cannot): (Vec<usize>, Vec<usize>) =
        changed(state).into_iter().partition(|&at| steps[at].reverse.is_some());
    can.reverse();
    (can, cannot)
}

fn names(steps: &[Step], which: &[usize]) -> String {
    let listed: Vec<String> = which.iter().map(|&at| format!("{}. {}", at + 1, steps[at].title)).collect();
    if listed.is_empty() { word("nothing") } else { listed.join(", ") }
}

/// What the page can do now. At most one primary button.
pub fn controls<'a>(plans: &'a Plans, palette: &Palette) -> Vec<Element<'a, Message>> {
    let button = |title: String, press: Message, look: Look| text_button(&title, Some(press), look, palette);
    let Some(chosen) = &plans.chosen else {
        return Vec::new();
    };
    let Some(state) = &chosen.state else {
        let others = chosen.others().len();
        let run = match others {
            0 => word("run_checks"),
            _ => words("run_checks_on", &[("n", &(others + 1).to_string())]),
        };
        let ready = (others == 0 || chosen.wave_size().is_some()).then_some(Message::Check);
        return vec![
            button(tr("Cancel"), Message::Close, Look::Normal),
            text_button(&run, ready, Look::Primary, palette),
        ];
    };
    let (can, _) = undoable(&chosen.steps, state);
    if chosen.reverting {
        return vec![
            button(tr("Cancel"), Message::CancelRevert, Look::Normal),
            button(word("approve_undo"), Message::ApproveRevert, Look::Primary),
        ];
    }
    let undo = || (state.can_undo && !can.is_empty()).then(|| button(word("undo"), Message::AskRevert, Look::Danger));
    let close = || button(tr("Close"), Message::Close, Look::Normal);
    match state.phase {
        Phase::Checking => Vec::new(),
        Phase::Applying | Phase::Reverting if chosen.stopping => {
            vec![text_button(&word("stopping"), None, Look::Normal, palette)]
        }
        Phase::Applying | Phase::Reverting => vec![button(word("stop"), Message::Stop, Look::Normal)],
        Phase::Paused => {
            let next = chosen.rollout.map_or(1, |size| state.ran.div_ceil(size) + 1);
            vec![
                button(word("stop_here"), Message::Stop, Look::Normal),
                button(words("continue_wave", &[("n", &next.to_string())]), Message::Continue, Look::Primary),
            ]
        }
        Phase::Planned if state.needed.contains(&true) => vec![
            button(word("decline"), Message::Close, Look::Normal),
            button(
                match chosen.rollout {
                    Some(_) => words("approve_on", &[("n", &chosen.parts.len().to_string())]),
                    None => word("approve"),
                },
                Message::Approve,
                Look::Primary,
            ),
        ],
        Phase::Planned => undo().into_iter().chain([close()]).collect(),
        Phase::Reverted => vec![close()],
        Phase::Done => undo().into_iter().chain([close()]).collect(),
        Phase::Failed => {
            // The approved plan is still the same, so run it again; unless the server's state is unknown.
            let known = state.problem.as_ref().filter(|problem| !problem.unknown_outcome());
            let again = match known.and_then(|problem| problem.step) {
                // A rollout also retries after a stop between two waves, which is at no step.
                _ if chosen.rollout.is_some() && known.is_some() && state.can_apply && !state.needed.is_empty() => {
                    button(word("retry_rollout"), Message::Approve, Look::Primary)
                }
                Some(step) if state.can_apply => {
                    button(words("retry", &[("n", &(step + 1).to_string())]), Message::Approve, Look::Primary)
                }
                _ => button(word("check_again"), Message::Check, Look::Primary),
            };
            undo().into_iter().chain([close(), again]).collect()
        }
    }
}

fn command<'a>(name: String, line: &str, palette: &Palette) -> Element<'a, Message> {
    column![label(name, palette.fg_dim), code(line.trim_end().to_string(), palette)].spacing(XS).into()
}

/// Commands and output, whole: they wrap and are never cut.
fn code<'a>(content: String, palette: &Palette) -> Element<'a, Message> {
    let line = palette.line;
    let lines = text(content)
        .font(MONO)
        .size(porthmos_ui::text::BODY)
        .color(palette.fg)
        .wrapping(text::Wrapping::WordOrGlyph)
        .width(Length::Fill);
    let background = Background::Color(palette.terminal);
    container(lines)
        .padding(SM)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(background),
            border: Border { color: line, width: 1.0, ..Border::default() },
            ..container::Style::default()
        })
        .into()
}

/// The step's commands; `token_from` is the server whose join token its change gets as input.
fn commands<'a>(step: &Step, token_from: Option<&str>, palette: &Palette) -> Element<'a, Message> {
    let mut list = column![command(word("check"), &step.check, palette)].spacing(SM);
    if let Some(server) = token_from {
        list = list.push(command(words("token_first", &[("server", server)]), READ_TOKEN, palette));
    }
    list = list.push(command(word("action"), &step.action, palette));
    list = list.push(command(word("verify"), &step.verify, palette));
    list = match &step.reverse {
        Some(reverse) => list.push(command(word("reverse"), reverse, palette)),
        None => list.push(label(word("no_reverse"), palette.warn)),
    };
    list.into()
}

/// The words and mark of a step's state; never colour alone.
pub fn status(state: Option<&PlanState>, at: usize) -> (&'static str, &'static str) {
    let Some(state) = state else {
        return ("\u{25cb}", "not_checked");
    };
    match state.steps[at] {
        StepState::Running => ("\u{25cf}", "running"),
        StepState::Changed => ("\u{2713}", "done"),
        StepState::Unchanged => ("\u{2713}", "already"),
        StepState::Failed => ("\u{2715}", "failed"),
        StepState::Reverted => ("\u{21ba}", "undone"),
        StepState::Irreversible => ("\u{25b2}", "kept"),
        StepState::Waiting => match state.needed.get(at) {
            Some(true) => ("\u{25cb}", "needed"),
            Some(false) => ("\u{2713}", "already"),
            None => ("\u{25cb}", "not_checked"),
        },
    }
}

fn step<'a>(chosen: &'a Chosen, at: usize, palette: &Palette) -> Element<'a, Message> {
    let step = &chosen.steps[at];
    let part = &chosen.parts[chosen.part_of[at]];
    let state = chosen.state.as_ref();
    let (mark, key) = status(state, at);
    let color = match key {
        "failed" => palette.err,
        "kept" => palette.warn,
        "done" | "already" => palette.ok,
        _ => palette.fg_dim,
    };
    let runs_as = if step.root { word("root") } else { word("user") };
    let changes = if step.reverse.is_some() { word("can_undo") } else { word("cannot_undo") };
    // Everything is readable until it is approved; afterwards the step at work, and what the person opens.
    let approving = state.is_none_or(|state| state.phase == Phase::Planned && state.needed.get(at) == Some(&true));
    let at_work = matches!(state.map(|state| state.steps[at]), Some(StepState::Running | StepState::Failed));
    let shown = approving || at_work || chosen.open.contains(&at);
    let mut head = row![
        label(format!("{mark} {}", word(key)), color).width(Length::Fixed(STATUS_WIDTH)),
        column![
            bold_label(format!("{}. {}", at + 1, step.title), palette.fg_bright)
                .wrapping(text::Wrapping::Word)
                .width(Length::Fill),
            wrapped_label(
                if chosen.is_cluster() {
                    format!("{} \u{b7} {runs_as} \u{b7} {changes}", fit(&part.connection, NAME_CELLS))
                } else {
                    format!("{runs_as} \u{b7} {changes}")
                },
                palette.fg_dim
            ),
        ]
        .width(Length::Fill),
    ]
    .spacing(SM)
    .align_y(alignment::Vertical::Center);
    if !approving && !at_work {
        let title = if shown { word("hide") } else { word("show") };
        head = head.push(compact_button(&title, Some(Message::Toggle(at)), palette));
    }
    let mut body = column![head].spacing(SM);
    if shown {
        body = body.push(commands(step, part.takes_token.then(|| chosen.server()), palette));
        if let Some(output) = state.map(|state| &state.output[at]).filter(|output| !output.is_empty()) {
            body = body.push(command(word("output"), output, palette));
        }
    }
    column![body, container(iced::widget::space()).width(Length::Fill).height(1.0).style(filled(palette.line))]
        .spacing(SM)
        .into()
}

fn reason(problem: &Problem) -> String {
    let key = match problem.code.as_str() {
        "plans.not_connected" => "not_connected",
        "blueprint.unsupported_system" => "unsupported",
        "blueprint.command_failed" => "command_failed",
        "blueprint.check_still_fails" => "check_still_fails",
        "blueprint.not_reverted" => "not_reverted",
        "plans.no_join_token" => "no_join_token",
        _ if problem.stopped() => "stopped",
        _ if problem.unknown_outcome() => "unknown_outcome",
        _ => "other",
    };
    word(key)
}

/// What failed, why, what was changed and what was not.
fn failure<'a>(chosen: &Chosen, state: &PlanState, problem: &Problem, palette: &Palette) -> Element<'a, Message> {
    let steps = &chosen.steps;
    let total = steps.len().to_string();
    let heading = match problem.step {
        Some(at) => words("failed_at", &[("n", &(at + 1).to_string()), ("total", &total), ("step", &steps[at].title)]),
        None => word("failed_plan"),
    };
    let heading = bold_label(format!("\u{2715} {heading}"), palette.err).wrapping(text::Wrapping::Word);
    let mut lines = column![heading.width(Length::Fill)].spacing(SM);
    lines = lines.push(wrapped_label(reason(problem), palette.fg));
    lines = lines.push(code(problem.text.clone(), palette));
    if !state.needed.is_empty() {
        lines = lines.push(wrapped_label(words("changed", &[("list", &names(steps, &changed(state)))]), palette.fg));
        let rest: Vec<usize> =
            (0..steps.len()).filter(|&at| state.steps[at] == StepState::Waiting && state.needed[at]).collect();
        lines = lines.push(wrapped_label(words("not_changed", &[("list", &names(steps, &rest))]), palette.fg));
        if problem.step.is_some() && !problem.stopped() {
            lines = lines.push(wrapped_label(word("partly"), palette.warn));
        }
    }
    lines.into()
}

fn undo_review<'a>(chosen: &'a Chosen, state: &PlanState, palette: &Palette) -> Element<'a, Message> {
    let steps = &chosen.steps;
    let (can, cannot) = undoable(steps, state);
    let mut page = column![wrapped_label(word("undo_note"), palette.fg)].spacing(MD);
    if !cannot.is_empty() {
        page = page.push(wrapped_label(words("undo_cannot", &[("list", &names(steps, &cannot))]), palette.warn));
    }
    for at in can {
        let step = &steps[at];
        let title = bold_label(format!("{}. {}", at + 1, step.title), palette.fg_bright);
        let reverse = step.reverse.as_deref().unwrap_or_default();
        let mut review = column![title].spacing(XS);
        if chosen.is_cluster() {
            let server = fit(&chosen.parts[chosen.part_of[at]].connection, NAME_CELLS);
            review = review.push(label(server, palette.fg_dim));
        }
        page = page.push(review.push(command(word("reverse"), reverse, palette)).push(command(
            word("check"),
            &step.check,
            palette,
        )));
    }
    page.into()
}

/// The name of a built-in blueprint as the person reads it.
pub fn bundled_title(name: &str) -> String {
    word(&name.replace('-', "_"))
}

fn offered<'a>(palette: &Palette) -> Element<'a, Message> {
    let mut buttons = row![].spacing(SM);
    for (at, blueprint) in BUNDLED.iter().enumerate() {
        let look = if at == 0 { Look::Primary } else { Look::Normal };
        let title = bundled_title(blueprint.name());
        buttons = buttons.push(text_button(&title, Some(Message::Bundled(at)), look, palette));
    }
    buttons.push(text_button(&word("open_file"), Some(Message::Browse), Look::Normal, palette)).wrap().into()
}

/// The form of a new cluster: its server is the one chosen above.
fn cluster_form<'a>(plans: &'a Plans, palette: &Palette) -> Element<'a, Message> {
    let mut form = column![bold_label(word("k3s_cluster"), palette.fg_bright)].spacing(SM);
    if plans.connections.len() < 2 {
        return form.push(wrapped_label(word("cluster_needs_servers"), palette.fg_dim)).into();
    }
    form = form.push(wrapped_label(word("cluster_intro"), palette.fg));
    let agents = plans.agents();
    let others = plans.connections.iter().filter(|name| Some(*name) != plans.connection.as_ref());
    for name in others {
        let ticked = checkbox(agents.contains(name))
            .label(fit(name, NAME_CELLS))
            .on_toggle(|on| Message::Agent(name.clone(), on))
            .style(crate::view::checkbox::style(palette))
            .text_size(13.0);
        form = form.push(ticked);
    }
    let address = text_input("10.0.0.11", &plans.address)
        .on_input(Message::Address)
        .on_submit(Message::Cluster)
        .style(crate::view::input::style(palette))
        .size(porthmos_ui::text::BODY)
        .width(Length::Fixed(ADDRESS_WIDTH));
    let show = plans.cluster().map(|_| Message::Cluster);
    form.push(wrapped_label(word("cluster_address"), palette.fg_dim))
        .push(address)
        .push(text_button(&word("cluster_show"), show, Look::Normal, palette))
        .into()
}

fn choice<'a>(plans: &'a Plans, palette: &Palette) -> Element<'a, Message> {
    let past = history(&plans.history, palette);
    // The manifest and the history need no server.
    let manifest = manifest::view(&plans.manifest, palette).map(Message::Manifest);
    if plans.connections.is_empty() {
        let connect = text_button(&tr("Show connections"), Some(Message::Connections), Look::Primary, palette);
        return column![wrapped_label(word("connect_first"), palette.fg), connect, manifest, past].spacing(MD).into();
    }
    let servers = pick_list(plans.connections.clone(), plans.connection.clone(), Message::Connection)
        .style(crate::view::dropdown::style(palette))
        .menu_style(crate::view::dropdown::menu_style(palette))
        .text_size(porthmos_ui::text::BODY);
    let mut page = column![
        wrapped_label(word("intro"), palette.fg),
        row![label(word("server"), palette.fg_dim), servers].spacing(SM).align_y(alignment::Vertical::Center),
        offered(palette),
        cluster_form(plans, palette),
    ]
    .spacing(MD);
    if let Some(problem) = &plans.problem {
        page = page.push(code(problem.clone(), palette));
    }
    page.push(manifest).push(past).into()
}

/// The words, mark and colour of how a past plan ended.
pub fn outcome(result: Outcome) -> (&'static str, &'static str) {
    match result {
        Outcome::Done => ("\u{2713}", "done"),
        Outcome::Failed => ("\u{2715}", "failed"),
        Outcome::Undone => ("\u{21ba}", "undone"),
        Outcome::UndoFailed => ("\u{2715}", "undo_failed"),
        Outcome::Unknown => ("\u{25b2}", "no_result"),
    }
}

fn past_title(name: &str) -> String {
    let known = name == CLUSTER || BUNDLED.iter().any(|blueprint| blueprint.name() == name);
    if known { bundled_title(name) } else { fit(name, NAME_CELLS) }
}

fn entry<'a>(record: &AuditRecord, palette: &Palette) -> Element<'a, Message> {
    let [when, who, _, action] = audit::columns(record);
    let line = format!("{when} \u{b7} {who} \u{b7} {action} \u{b7} {}", audit::outcome_text(record.outcome));
    let summary = audit::summary_text(record);
    column![label(line, palette.fg_muted), wrapped_label(summary, palette.fg_dim)].into()
}

fn past_plan<'a>(history: &History, at: usize, palette: &Palette) -> Element<'a, Message> {
    let plan = &history.plans[at];
    let (mark, key) = outcome(plan.result);
    let color = match plan.result {
        Outcome::Done => palette.ok,
        Outcome::Failed | Outcome::UndoFailed => palette.err,
        Outcome::Undone => palette.fg,
        Outcome::Unknown => palette.warn,
    };
    let open = history.open.contains(&at);
    let title = if open { word("hide") } else { word("entries") };
    let [when, who, ..] = audit::columns(&plan.entries[0]);
    let head = row![
        label(format!("{mark} {}", word(key)), color).width(Length::Fixed(STATUS_WIDTH)),
        column![
            bold_label(
                words("plan_title", &[("name", &past_title(&plan.name)), ("server", &fit(&plan.server, NAME_CELLS))]),
                palette.fg_bright
            )
            .wrapping(text::Wrapping::Word)
            .width(Length::Fill),
            wrapped_label(words("approved_by", &[("who", &who), ("when", &when)]), palette.fg_dim),
        ]
        .width(Length::Fill),
        compact_button(&title, Some(Message::Entries(at)), palette),
    ]
    .spacing(SM)
    .align_y(alignment::Vertical::Center);
    let mut body = column![head].spacing(SM);
    if open {
        for record in &plan.entries {
            body = body.push(entry(record, palette));
        }
    }
    column![body, container(iced::widget::space()).width(Length::Fill).height(1.0).style(filled(palette.line))]
        .spacing(SM)
        .into()
}

fn history<'a>(history: &'a History, palette: &Palette) -> Element<'a, Message> {
    let mut list = column![bold_label(word("history"), palette.fg_bright)].spacing(SM);
    if let Some(status) = history.status.as_ref().filter(|status| !matches!(status, AuditStatus::Intact { .. })) {
        list = list.push(wrapped_label(audit::status_text(status), audit::status_color(status, palette)));
    }
    if history.locked {
        list = list.push(wrapped_label(i18n::text("local_data.sealed_entry"), palette.warn));
    } else if history.status.is_some() && history.plans.is_empty() {
        list = list.push(wrapped_label(word("no_history"), palette.fg_dim));
    }
    for at in 0..history.plans.len() {
        list = list.push(past_plan(history, at, palette));
    }
    list.into()
}

/// How many of the needed steps have ended, and how many there are.
pub fn progress(state: &PlanState) -> (usize, usize) {
    let needed = state.needed.iter().enumerate().filter(|(_, needed)| **needed);
    let (mut done, mut total) = (0, 0);
    for (at, _) in needed {
        total += 1;
        done += usize::from(matches!(state.steps[at], StepState::Changed | StepState::Unchanged));
    }
    (done, total)
}

fn headline<'a>(chosen: &Chosen, palette: &Palette) -> Element<'a, Message> {
    let Some(state) = &chosen.state else {
        let mut servers: Vec<&str> = chosen.parts.iter().map(|part| part.connection.as_str()).collect();
        servers.extend(chosen.others().into_iter().map(String::as_str));
        servers.dedup();
        return wrapped_label(words("nothing_ran", &[("server", &servers.join(", "))]), palette.fg).into();
    };
    let line = |key: &str| wrapped_label(word(key), palette.fg).into();
    match state.phase {
        Phase::Checking => line("checking"),
        Phase::Planned if state.needed.contains(&true) => line("planned"),
        Phase::Planned => line("nothing_to_do"),
        Phase::Applying => {
            let (done, total) = progress(state);
            let (line_color, accent) = (palette.line, palette.accent);
            let bar = progress_bar(0.0..=total.max(1) as f32, done as f32).girth(BAR_HEIGHT).style(move |_| {
                progress_bar::Style {
                    background: Background::Color(line_color),
                    bar: Background::Color(accent),
                    border: Border::default(),
                }
            });
            let values = [("n", done.to_string()), ("total", total.to_string())];
            let values: Vec<(&str, &str)> = values.iter().map(|(key, value)| (*key, value.as_str())).collect();
            column![label(words("progress", &values), palette.fg), bar].spacing(XS).into()
        }
        Phase::Done => {
            let key = if chosen.rollout.is_some() { "all_healthy" } else { "all_done" };
            wrapped_label(format!("\u{2713} {}", word(key)), palette.ok).into()
        }
        Phase::Paused => match chosen.rollout {
            Some(size) => rollout::paused(chosen, state, size, palette),
            None => line("planned"),
        },
        Phase::Reverting => line("undoing"),
        Phase::Reverted => wrapped_label(format!("\u{21ba} {}", word("all_undone")), palette.fg).into(),
        Phase::Failed => match &state.problem {
            Some(problem) => match chosen.rollout {
                Some(size) => rollout::failure(chosen, state, problem, size, palette),
                None => failure(chosen, state, problem, palette),
            },
            None => line("failed_plan"),
        },
    }
}

/// The cluster's nodes once they are listed; until then, the command that will list them.
fn nodes<'a>(server: &str, listed: Option<&[Node]>, palette: &Palette) -> Element<'a, Message> {
    let Some(listed) = listed else {
        return command(words("nodes_after", &[("server", server)]), LIST_NODES, palette);
    };
    let mut table =
        column![bold_label(words("nodes", &[("n", &listed.len().to_string())]), palette.fg_bright)].spacing(XS);
    if listed.is_empty() {
        table = table.push(wrapped_label(words("nodes_unread", &[("server", server)]), palette.warn));
    }
    for node in listed {
        let color = if node.status == "Ready" { palette.ok } else { palette.warn };
        table = table.push(
            row![
                label(fit(&node.status, NAME_CELLS), color).width(Length::Fixed(STATUS_WIDTH)),
                wrapped_label(format!("{} \u{b7} {} \u{b7} {}", node.name, node.roles, node.version), palette.fg),
            ]
            .spacing(SM),
        );
    }
    table.into()
}

pub fn body<'a>(plans: &'a Plans, palette: &Palette) -> Element<'a, Message> {
    let page = match &plans.chosen {
        None => choice(plans, palette),
        Some(chosen) => match &chosen.state {
            Some(state) if chosen.reverting && chosen.rollout.is_some() => rollout::undo_review(chosen, state, palette),
            Some(state) if chosen.reverting => undo_review(chosen, state, palette),
            _ => {
                let mut page = column![headline(chosen, palette)].spacing(MD);
                if chosen.is_cluster() {
                    let listed = chosen.state.as_ref().and_then(|state| state.nodes.as_deref());
                    page = page.push(nodes(chosen.server(), listed, palette));
                }
                match chosen.rollout {
                    Some(size) => page = page.push(rollout::plan(chosen, size, palette)),
                    None => {
                        // Above the commands, where it is seen before the checks are run.
                        if chosen.state.is_none() && !chosen.is_cluster() {
                            page = page.push(rollout::form(plans, chosen, palette));
                        }
                        for at in 0..chosen.steps.len() {
                            page = page.push(step(chosen, at, palette));
                        }
                    }
                }
                page.into()
            }
        },
    };
    scrollable(container(page).padding(LG).width(Length::Fill))
        .style(scroll::style(palette))
        .height(Length::Fill)
        .into()
}
