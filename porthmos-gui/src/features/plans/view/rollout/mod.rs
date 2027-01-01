//! One blueprint on several servers: which servers, the commands once, then each wave's servers and how they are.

use std::ops::Range;

use iced::widget::{checkbox, column, container, row, text, text_input};
use iced::{Element, Length, alignment};
use porthmos_feature_plans::{FAILED_UNITS, Phase, PlanState, Problem, StepState, UNHEALTHY, Unhealthy};
use porthmos_ui::spacing::{MD, SM, XS};

use super::{ADDRESS_WIDTH, NAME_CELLS, STATUS_WIDTH, code, command, commands, reason, undoable, word, words};
use crate::features::labels;
use crate::features::plans::{Chosen, Message, Plans};
use crate::theme::Palette;
use crate::view::button::{Look, compact_button, text_button};
use crate::view::text_fit::fit;
use crate::view::{bold_label, filled, label, wrapped_label};

/// The steps of the plan that belong to the server at `part`: every server has the same blueprint.
fn range(chosen: &Chosen, part: usize) -> Range<usize> {
    let count = chosen.parts[0].blueprint.steps().len();
    part * count..(part + 1) * count
}

/// How many newly failed units are named for one server.
const SHOWN_UNITS: usize = 5;

fn server(chosen: &Chosen, part: usize) -> String {
    fit(&chosen.parts[part].connection, NAME_CELLS)
}

fn servers(chosen: &Chosen, parts: &[usize]) -> String {
    let listed: Vec<String> = parts.iter().map(|&part| server(chosen, part)).collect();
    if listed.is_empty() { word("nothing") } else { listed.join(", ") }
}

/// The mark and words of one server's steps; never colour alone.
pub fn status(state: &PlanState, steps: Range<usize>) -> (&'static str, &'static str) {
    let all = &state.steps[steps.clone()];
    let has = |wanted| all.contains(&wanted);
    let needed = |at: usize| state.needed.get(at) == Some(&true);
    if has(StepState::Failed) {
        ("\u{2715}", "failed")
    } else if has(StepState::Running) {
        ("\u{25cf}", "running")
    } else if has(StepState::Reverted) {
        ("\u{21ba}", "undone")
    } else if state.needed.is_empty() {
        ("\u{25cb}", "not_checked")
    } else if steps.clone().any(|at| state.steps[at] == StepState::Waiting && needed(at)) {
        // Once it has stopped, nothing more runs by itself.
        ("\u{25cb}", if state.phase == Phase::Failed { "not_run" } else { "needed" })
    } else if has(StepState::Changed) || has(StepState::Irreversible) {
        ("\u{2713}", "done")
    } else {
        ("\u{2713}", "already")
    }
}

fn divider<'a>(palette: &Palette) -> Element<'a, Message> {
    container(iced::widget::space()).width(Length::Fill).height(1.0).style(filled(palette.line)).into()
}

/// The other servers that get the same blueprint, and how many at a time.
pub fn form<'a>(plans: &'a Plans, chosen: &'a Chosen, palette: &Palette) -> Element<'a, Message> {
    // A ticked server that dropped stays listed: the checks then refuse and name it.
    let mut names: Vec<&String> = plans.connections.iter().chain(&chosen.more).collect();
    names.retain(|name| name.as_str() != chosen.server());
    names.sort();
    names.dedup();
    let mut form = column![bold_label(word("more_servers"), palette.fg_bright)].spacing(SM);
    if names.is_empty() {
        return form.push(wrapped_label(word("no_more_servers"), palette.fg_dim)).into();
    }
    form = form.push(wrapped_label(word("more_note"), palette.fg));
    let all = |title: &str, on| text_button(&word(title), Some(Message::AllServers(on)), Look::Normal, palette);
    form = form.push(row![all("select_all", true), all("select_none", false)].spacing(SM));
    if !plans.labels.is_empty() {
        form = form.push(wrapped_label(word("pick_labels"), palette.fg_dim));
        form = form.push(labels::buttons(&plans.labels, None, None, Message::Pick, palette));
    }
    for name in names {
        let ticked = checkbox(chosen.more.contains(name))
            .label(fit(name, NAME_CELLS))
            .on_toggle(|on| Message::More(name.clone(), on))
            .style(crate::view::checkbox::style(palette))
            .text_size(13.0);
        form = form.push(ticked);
    }
    let size = text_input("10", &chosen.wave)
        .on_input(Message::Wave)
        .on_submit(Message::Check)
        .style(crate::view::input::style(palette))
        .size(porthmos_ui::text::BODY)
        .width(Length::Fixed(ADDRESS_WIDTH));
    form = form.push(wrapped_label(word("wave_size"), palette.fg_dim)).push(size);
    if chosen.wave_size().is_none() {
        form = form.push(wrapped_label(word("wave_invalid"), palette.err));
    }
    if !chosen.others().is_empty() {
        let pause = checkbox(chosen.pause)
            .label(word("pause_waves"))
            .on_toggle(Message::Pause)
            .style(crate::view::checkbox::style(palette))
            .text_size(13.0);
        form = form.push(pause).push(wrapped_label(word("health_note"), palette.fg_dim));
    }
    form.into()
}

/// The blueprint's commands, once for all servers: open while they wait for approval.
fn blueprint<'a>(chosen: &'a Chosen, palette: &Palette) -> Element<'a, Message> {
    let planned = chosen.state.as_ref().is_some_and(|state| state.phase == Phase::Planned);
    let mut list =
        column![bold_label(word("every_server"), palette.fg_bright).wrapping(text::Wrapping::Word).width(Length::Fill)]
            .spacing(SM);
    for (at, step) in chosen.parts[0].blueprint.steps().iter().enumerate() {
        let shown = planned || chosen.open.contains(&at);
        let runs_as = if step.root { word("root") } else { word("user") };
        let changes = if step.reverse.is_some() { word("can_undo") } else { word("cannot_undo") };
        let mut head = row![
            column![
                bold_label(format!("{}. {}", at + 1, step.title), palette.fg_bright)
                    .wrapping(text::Wrapping::Word)
                    .width(Length::Fill),
                wrapped_label(format!("{runs_as} \u{b7} {changes}"), palette.fg_dim),
            ]
            .width(Length::Fill)
        ]
        .spacing(SM)
        .align_y(alignment::Vertical::Center);
        if !planned {
            let title = if shown { word("hide") } else { word("show") };
            head = head.push(compact_button(&title, Some(Message::Toggle(at)), palette));
        }
        list = list.push(head);
        if shown {
            list = list.push(commands(step, None, palette));
        }
    }
    list.push(divider(palette)).into()
}

fn server_row<'a>(chosen: &'a Chosen, state: &PlanState, part: usize, palette: &Palette) -> Element<'a, Message> {
    let steps = range(chosen, part);
    let (mark, key) = status(state, steps.clone());
    let color = match key {
        "failed" => palette.err,
        "done" | "already" => palette.ok,
        _ => palette.fg_dim,
    };
    let open = chosen.open_servers.contains(&part);
    let title = if open { word("hide") } else { word("show") };
    let mut name = column![label(server(chosen, part), palette.fg_bright)].spacing(XS).width(Length::Fill);
    if key == "needed" || key == "already" {
        let needed: Vec<String> = steps
            .clone()
            .filter(|&at| state.needed.get(at) == Some(&true))
            .map(|at| (at - steps.start + 1).to_string())
            .collect();
        let will =
            if needed.is_empty() { word("nothing_here") } else { words("will_run", &[("list", &needed.join(", "))]) };
        name = name.push(wrapped_label(will, palette.fg_dim));
    }
    let head = row![
        label(format!("{mark} {}", word(key)), color).width(Length::Fixed(STATUS_WIDTH)),
        name,
        compact_button(&title, Some(Message::ToggleServer(part)), palette),
    ]
    .spacing(SM)
    .align_y(alignment::Vertical::Center);
    let mut body = column![head].spacing(SM);
    if let Some((_, why)) = state.unhealthy.iter().find(|(at, _)| *at == part) {
        body = body.push(wrapped_label(format!("\u{2715} {}", unhealthy(chosen, why)), palette.err));
    }
    for at in steps.clone() {
        let output = &state.output[at];
        if (open || state.steps[at] == StepState::Failed) && !output.is_empty() {
            let step = format!("{}. {}", at - steps.start + 1, chosen.steps[at].title);
            let title = wrapped_label(format!("{step} \u{b7} {}", word("output")), palette.fg_dim);
            body = body.push(column![title, code(output.clone(), palette)].spacing(XS));
        }
    }
    body.into()
}

/// The commands once, then every wave with its servers.
pub fn plan<'a>(chosen: &'a Chosen, size: usize, palette: &Palette) -> Element<'a, Message> {
    let mut page = column![blueprint(chosen, palette)].spacing(MD);
    let Some(state) = &chosen.state else {
        return page.into();
    };
    let health = column![
        bold_label(word("health_title"), palette.fg_bright),
        wrapped_label(word("health_note"), palette.fg_dim),
        command(word("health_units"), FAILED_UNITS, palette),
    ];
    page = page.push(health.spacing(XS));
    let total = chosen.parts.len().div_ceil(size).to_string();
    for wave in 0..chosen.parts.len().div_ceil(size) {
        let title = words("wave", &[("n", &(wave + 1).to_string()), ("total", &total)]);
        let mut list = column![bold_label(title, palette.fg_bright)].spacing(SM);
        for part in wave * size..chosen.parts.len().min((wave + 1) * size) {
            list = list.push(server_row(chosen, state, part, palette));
        }
        page = page.push(list.push(divider(palette)));
    }
    page.into()
}

/// Why one server did not pass, in words; what the server said is bounded and already made safe to show.
pub fn unhealthy(chosen: &Chosen, why: &Unhealthy) -> String {
    match why {
        Unhealthy::NoAnswer => word("health_no_answer"),
        Unhealthy::Verify(at) => {
            let title = chosen.parts[0].blueprint.steps().get(*at).map_or("", |step| step.title.as_str());
            words("health_verify", &[("n", &(at + 1).to_string()), ("step", title)])
        }
        Unhealthy::Units(units) => {
            let mut listed: Vec<String> = units.iter().take(SHOWN_UNITS).map(|unit| fit(unit, NAME_CELLS)).collect();
            if units.len() > SHOWN_UNITS {
                listed.push("\u{2026}".into());
            }
            words("health_new_units", &[("n", &units.len().to_string()), ("list", &listed.join(", "))])
        }
        Unhealthy::UnitsUnread => word("health_unread"),
    }
}

/// What a paused rollout waits for.
pub fn paused<'a>(chosen: &Chosen, state: &PlanState, size: usize, palette: &Palette) -> Element<'a, Message> {
    let done = state.ran.div_ceil(size);
    let total = chosen.parts.len().div_ceil(size).to_string();
    let values = [("n", done.to_string()), ("total", total), ("next", (done + 1).to_string())];
    let values: Vec<(&str, &str)> = values.iter().map(|(key, value)| (*key, value.as_str())).collect();
    wrapped_label(format!("\u{2713} {}", words("wave_paused", &values)), palette.fg).into()
}

/// The servers that failed, and those the rollout never got to.
pub fn outcome(chosen: &Chosen, state: &PlanState) -> (Vec<usize>, Vec<usize>) {
    let parts = 0..chosen.parts.len();
    let failed = parts.clone().filter(|&part| state.steps[range(chosen, part)].contains(&StepState::Failed));
    let waiting = |part| state.steps[range(chosen, part)].iter().all(|step| *step == StepState::Waiting);
    (failed.collect(), parts.filter(|&part| waiting(part)).collect())
}

/// Where it stopped, on which servers, and what was not touched.
pub fn failure<'a>(
    chosen: &Chosen, state: &PlanState, problem: &Problem, size: usize, palette: &Palette,
) -> Element<'a, Message> {
    let (failed, mut unreached) = outcome(chosen, state);
    let sick = problem.code == UNHEALTHY;
    // Between two waves a retry's later servers still show what the first run did: count what this run reached.
    let between = problem.step.is_none() && (problem.stopped() || sick);
    if between {
        unreached = (state.ran..chosen.parts.len()).collect();
    }
    let total = chosen.parts.len().div_ceil(size).to_string();
    let reached = chosen.parts.len() - unreached.len();
    let heading = match failed.first() {
        _ if state.needed.is_empty() => word("failed_plan"),
        _ if sick => words("rollout_unhealthy", &[("n", &state.ran.div_ceil(size).to_string()), ("total", &total)]),
        Some(&part) => words("rollout_failed", &[("n", &(part / size + 1).to_string()), ("total", &total)]),
        None => words("rollout_stopped", &[("n", &reached.div_ceil(size).to_string()), ("total", &total)]),
    };
    let heading = bold_label(format!("\u{2715} {heading}"), palette.err).wrapping(text::Wrapping::Word);
    let mut lines = column![heading.width(Length::Fill)].spacing(SM);
    let why = match between {
        true if sick => word("unhealthy_why"),
        true => word("stopped_wave"),
        false => reason(problem),
    };
    lines = lines.push(wrapped_label(why, palette.fg));
    if state.needed.is_empty() {
        return lines.push(code(problem.text.clone(), palette)).into();
    }
    for (part, why) in &state.unhealthy {
        let line = format!("{}: {}", server(chosen, *part), unhealthy(chosen, why));
        lines = lines.push(wrapped_label(line, palette.err));
    }
    for &part in &failed {
        let steps = range(chosen, part);
        let Some(at) = steps.clone().find(|&at| state.steps[at] == StepState::Failed) else {
            continue;
        };
        let values = [server(chosen, part), (at - steps.start + 1).to_string(), chosen.steps[at].title.clone()];
        let line = words("failed_on", &[("server", &values[0]), ("n", &values[1]), ("step", &values[2])]);
        lines = lines.push(wrapped_label(line, palette.err));
    }
    let changed: Vec<usize> = (0..chosen.parts.len())
        .filter(|&part| state.steps[range(chosen, part)].contains(&StepState::Changed))
        .collect();
    lines = lines.push(wrapped_label(words("changed", &[("list", &servers(chosen, &changed))]), palette.fg));
    lines = lines.push(wrapped_label(words("not_reached", &[("list", &servers(chosen, &unreached))]), palette.fg));
    if !failed.is_empty() && !problem.stopped() {
        lines = lines.push(wrapped_label(word("partly"), palette.warn));
    }
    if state.can_apply {
        lines = lines.push(wrapped_label(word("retry_note"), palette.fg_dim));
    }
    lines.into()
}

/// Each command of an undo once, with the servers it will run on, in the order it runs on them.
pub fn undo_review<'a>(chosen: &'a Chosen, state: &PlanState, palette: &Palette) -> Element<'a, Message> {
    let steps = chosen.parts[0].blueprint.steps();
    let (can, cannot) = undoable(&chosen.steps, state);
    let on = |which: &[usize], step: usize| -> Vec<usize> {
        which.iter().filter(|&&at| at % steps.len() == step).map(|&at| at / steps.len()).collect()
    };
    let mut page =
        column![wrapped_label(word("undo_note"), palette.fg), wrapped_label(word("undo_servers"), palette.fg)]
            .spacing(MD);
    for (at, step) in steps.iter().enumerate() {
        let kept = on(&cannot, at);
        if !kept.is_empty() {
            let list = format!("{}. {} ({})", at + 1, step.title, servers(chosen, &kept));
            page = page.push(wrapped_label(words("undo_cannot", &[("list", &list)]), palette.warn));
        }
    }
    for (at, step) in steps.iter().enumerate().rev() {
        let parts = on(&can, at);
        if parts.is_empty() {
            continue;
        }
        let reverse = step.reverse.as_deref().unwrap_or_default();
        let review = column![
            bold_label(format!("{}. {}", at + 1, step.title), palette.fg_bright),
            wrapped_label(words("undo_on", &[("list", &servers(chosen, &parts))]), palette.fg_dim),
            command(word("reverse"), reverse, palette),
            command(word("check"), &step.check, palette),
        ];
        page = page.push(review.spacing(XS));
    }
    page.into()
}

#[cfg(test)]
mod tests;
