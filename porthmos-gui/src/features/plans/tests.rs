use iced::Task;
use porthmos_core::{Command, Envelope};
use porthmos_feature_plans::{BUILT_IN, Phase, PlanCommand, PlanState, Problem, StepState};

use super::*;
use crate::features::Effect;

fn shell() -> Shell<'static, ()> {
    Shell::new(vec!["web".into()], Some("web".into()), &[])
}

/// The kinds of the commands a message sent to the engine.
fn sent(plans: &mut Plans, message: Message) -> Vec<&'static str> {
    let mut shell = shell();
    let _: Task<Message> = plans.update(&mut shell, message);
    let effects: Vec<Effect<()>> = shell.into_effects(|()| ());
    effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Command(Command::Feature(envelope)) => Some(match envelope.payload::<PlanCommand>()? {
                PlanCommand::Check { .. } => "check",
                PlanCommand::Apply { .. } => "apply",
                PlanCommand::Revert { .. } => "revert",
                PlanCommand::Stop { .. } => "stop",
                PlanCommand::Internal(_) => "internal",
            }),
            _ => None,
        })
        .collect()
}

fn state(phase: Phase, steps: Vec<StepState>) -> PlanState {
    let count = steps.len();
    PlanState {
        run: 1,
        connection: "web".into(),
        phase,
        needed: vec![true; count],
        steps,
        output: vec![String::new(); count],
        can_apply: true,
        can_undo: true,
        problem: None,
    }
}

#[test]
fn nothing_is_sent_until_the_person_approves_each_stage() {
    let mut plans = Plans::default();
    assert!(sent(&mut plans, Message::Bundled(0)).is_empty(), "showing a plan runs nothing");
    assert!(sent(&mut plans, Message::Approve).is_empty(), "a plan that was never checked cannot run");
    assert_eq!(sent(&mut plans, Message::Check), ["check"]);
    assert_eq!(sent(&mut plans, Message::Approve), ["apply"]);
    assert!(sent(&mut plans, Message::ApproveRevert).is_empty(), "undo must be shown first");
    assert!(sent(&mut plans, Message::AskRevert).is_empty());
    assert_eq!(sent(&mut plans, Message::ApproveRevert), ["revert"]);
}

#[test]
fn a_running_plan_cannot_be_closed_and_stale_states_are_ignored() {
    let mut plans = Plans::default();
    sent(&mut plans, Message::Bundled(0));
    sent(&mut plans, Message::Check);
    let count = plans.chosen.as_ref().unwrap().blueprint.steps().len();
    let running = state(Phase::Applying, vec![StepState::Waiting; count]);
    let mut other = running.clone();
    other.run = 9;
    let mut shell = shell();
    let _ = plans.event(&mut shell, &Envelope::new(PLANS_ID, other));
    assert!(!plans.busy());
    let _ = plans.event(&mut shell, &Envelope::new(PLANS_ID, running));
    assert!(plans.busy());
    sent(&mut plans, Message::Close);
    assert!(plans.chosen.is_some());
}

#[test]
fn a_failure_lists_what_changed_and_what_an_undo_would_reverse() {
    let blueprint = Blueprint::parse(BUILT_IN[0]).unwrap();
    let mut steps = vec![StepState::Waiting; blueprint.steps().len()];
    // ufw (reversible), firewall-allow-ssh (not reversible), then a failure.
    steps[..3].copy_from_slice(&[StepState::Changed, StepState::Changed, StepState::Failed]);
    let mut failed = state(Phase::Failed, steps);
    failed.problem = Some(Problem { step: Some(2), code: "blueprint.command_failed".into(), text: String::new() });
    assert_eq!(view::changed(&failed), [0, 1]);
    assert_eq!(view::undoable(blueprint.steps(), &failed), (vec![0], vec![1]));
    assert_eq!(view::status(Some(&failed), 2).1, "failed");
    assert_eq!(view::progress(&failed), (2, failed.steps.len()));
}

#[test]
fn a_file_that_is_not_a_blueprint_is_refused_with_why() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plan.toml");
    std::fs::write(&file, "format = 1\n").unwrap();
    assert!(parse_file(&file).is_err());
    assert!(parse_file(dir.path()).is_err());
    std::fs::write(&file, BUILT_IN[0].replace('\n', "\r\n")).unwrap();
    assert_eq!(parse_file(&file).unwrap().name(), "docker-host");
}

#[test]
fn every_built_in_blueprint_but_the_certificate_one_is_offered_under_its_own_name() {
    assert_eq!(BUNDLED.len(), BUILT_IN.len() - 1);
    assert!(BUNDLED.iter().all(|blueprint| blueprint.name() != "ssh-ca"));
    for (at, blueprint) in BUNDLED.iter().enumerate() {
        assert!(!view::bundled_title(blueprint.name()).starts_with("gui."), "{}", blueprint.name());
        let mut plans = Plans::default();
        sent(&mut plans, Message::Bundled(at));
        assert_eq!(plans.chosen.unwrap().blueprint.name(), blueprint.name());
    }
}
