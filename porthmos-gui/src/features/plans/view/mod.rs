//! The plan page: the choice, the plan with its exact commands, progress, failure and undo.

use iced::widget::{column, container, pick_list, progress_bar, row, scrollable, text};
use iced::{Background, Border, Element, Length, alignment};
use porthmos_core::i18n::{self, label as tr};
use porthmos_core::{AuditRecord, AuditStatus};
use porthmos_feature_plans::{Phase, PlanState, Problem, Step, StepState};
use porthmos_ui::MONO;
use porthmos_ui::spacing::{LG, MD, SM, XS};

use super::history::{History, Outcome};
use super::{BUNDLED, Chosen, Message, Plans};
use crate::app::audit_field;
use crate::theme::Palette;
use crate::view::audit;
use crate::view::button::{Look, compact_button, text_button};
use crate::view::text_fit::fit;
use crate::view::{bold_label, empty_state_with, filled, label, scroll, wrapped_label};

const BAR_HEIGHT: f32 = 6.0;
const STATUS_WIDTH: f32 = 140.0;
const NAME_CELLS: usize = 40;

fn words(key: &str, values: &[(&str, &str)]) -> String {
    i18n::text_with(&format!("gui.plans.{key}"), values)
}

fn word(key: &str) -> String {
    words(key, &[])
}

pub fn title(plans: &Plans) -> String {
    match &plans.chosen {
        Some(chosen) => words("plan_title", &[("name", chosen.blueprint.name()), ("server", &chosen.connection)]),
        None => word("title"),
    }
}

/// The counts of the plan, under its title.
pub fn summary(plans: &Plans) -> Option<String> {
    let steps = plans.chosen.as_ref()?.blueprint.steps();
    let root = steps.iter().filter(|step| step.root).count();
    let undo = steps.iter().filter(|step| step.reverse.is_some()).count();
    Some(words(
        "counts",
        &[("steps", &steps.len().to_string()), ("root", &root.to_string()), ("undo", &undo.to_string())],
    ))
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
        return vec![
            button(tr("Cancel"), Message::Close, Look::Normal),
            button(word("run_checks"), Message::Check, Look::Primary),
        ];
    };
    let (can, _) = undoable(chosen.blueprint.steps(), state);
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
        Phase::Planned if state.needed.contains(&true) => vec![
            button(word("decline"), Message::Close, Look::Normal),
            button(word("approve"), Message::Approve, Look::Primary),
        ],
        Phase::Planned => undo().into_iter().chain([close()]).collect(),
        Phase::Reverted => vec![close()],
        Phase::Done => undo().into_iter().chain([close()]).collect(),
        Phase::Failed => {
            // The approved plan is still the same, so run it again; unless the server's state is unknown.
            let known = state.problem.as_ref().filter(|problem| !problem.unknown_outcome());
            let again = match known.and_then(|problem| problem.step) {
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

fn commands<'a>(step: &Step, palette: &Palette) -> Element<'a, Message> {
    let mut list = column![
        command(word("check"), &step.check, palette),
        command(word("action"), &step.action, palette),
        command(word("verify"), &step.verify, palette),
    ]
    .spacing(SM);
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
    let step = &chosen.blueprint.steps()[at];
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
            wrapped_label(format!("{runs_as} \u{b7} {changes}"), palette.fg_dim),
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
        body = body.push(commands(step, palette));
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
        _ if problem.stopped() => "stopped",
        _ if problem.unknown_outcome() => "unknown_outcome",
        _ => "other",
    };
    word(key)
}

/// What failed, why, what was changed and what was not.
fn failure<'a>(chosen: &Chosen, state: &PlanState, problem: &Problem, palette: &Palette) -> Element<'a, Message> {
    let steps = chosen.blueprint.steps();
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
    let steps = chosen.blueprint.steps();
    let (can, cannot) = undoable(steps, state);
    let mut page = column![wrapped_label(word("undo_note"), palette.fg)].spacing(MD);
    if !cannot.is_empty() {
        page = page.push(wrapped_label(words("undo_cannot", &[("list", &names(steps, &cannot))]), palette.warn));
    }
    for at in can {
        let step = &steps[at];
        let title = bold_label(format!("{}. {}", at + 1, step.title), palette.fg_bright);
        let reverse = step.reverse.as_deref().unwrap_or_default();
        page = page.push(
            column![title, command(word("reverse"), reverse, palette), command(word("check"), &step.check, palette)]
                .spacing(XS),
        );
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

fn choice<'a>(plans: &'a Plans, palette: &Palette) -> Element<'a, Message> {
    let past = history(&plans.history, palette);
    if plans.connections.is_empty() {
        let text = word("connect_first");
        let empty = empty_state_with(text, tr("Show connections"), Message::Connections, palette);
        // The history is readable without a server.
        return if plans.history.plans.is_empty() {
            empty
        } else {
            let connect = text_button(&tr("Show connections"), Some(Message::Connections), Look::Primary, palette);
            column![wrapped_label(word("connect_first"), palette.fg), connect, past].spacing(MD).into()
        };
    }
    let servers = pick_list(plans.connections.clone(), plans.connection.clone(), Message::Connection)
        .style(crate::view::dropdown::style(palette))
        .menu_style(crate::view::dropdown::menu_style(palette))
        .text_size(porthmos_ui::text::BODY);
    let mut page = column![
        wrapped_label(word("intro"), palette.fg),
        row![label(word("server"), palette.fg_dim), servers].spacing(SM).align_y(alignment::Vertical::Center),
        offered(palette),
    ]
    .spacing(MD);
    if let Some(problem) = &plans.problem {
        page = page.push(code(problem.clone(), palette));
    }
    page.push(past).into()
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
    if BUNDLED.iter().any(|blueprint| blueprint.name() == name) { bundled_title(name) } else { fit(name, NAME_CELLS) }
}

fn entry<'a>(record: &AuditRecord, palette: &Palette) -> Element<'a, Message> {
    let [when, who, _, action] = audit::columns(record);
    let line = format!("{when} \u{b7} {who} \u{b7} {action} \u{b7} {}", audit::outcome_text(record.outcome));
    let summary = audit_field(record, "summary").to_string();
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
        return wrapped_label(words("nothing_ran", &[("server", &chosen.connection)]), palette.fg).into();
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
        Phase::Done => wrapped_label(format!("\u{2713} {}", word("all_done")), palette.ok).into(),
        Phase::Reverting => line("undoing"),
        Phase::Reverted => wrapped_label(format!("\u{21ba} {}", word("all_undone")), palette.fg).into(),
        Phase::Failed => match &state.problem {
            Some(problem) => failure(chosen, state, problem, palette),
            None => line("failed_plan"),
        },
    }
}

pub fn body<'a>(plans: &'a Plans, palette: &Palette) -> Element<'a, Message> {
    let page = match &plans.chosen {
        None => choice(plans, palette),
        Some(chosen) => match &chosen.state {
            Some(state) if chosen.reverting => undo_review(chosen, state, palette),
            _ => {
                let mut page = column![headline(chosen, palette)].spacing(MD);
                for at in 0..chosen.blueprint.steps().len() {
                    page = page.push(step(chosen, at, palette));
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
