use porthmos_feature_plans::{Phase, PlanState, StepState};

use super::status;

#[test]
fn a_servers_word_follows_its_own_steps() {
    use StepState::{Changed, Failed, Reverted, Running, Unchanged, Waiting};
    let of = |steps: [StepState; 2], needed: [bool; 2]| {
        let state = PlanState {
            run: 1,
            connection: "web".into(),
            phase: Phase::Applying,
            needed: needed.into(),
            steps: steps.into(),
            output: vec![String::new(); 2],
            can_apply: true,
            can_undo: true,
            nodes: None,
            problem: None,
        };
        status(&state, 0..2).1
    };
    assert_eq!(of([Changed, Failed], [true, true]), "failed");
    assert_eq!(of([Changed, Running], [true, true]), "running");
    assert_eq!(of([Changed, Waiting], [true, true]), "needed");
    assert_eq!(of([Changed, Waiting], [true, false]), "done");
    assert_eq!(of([Unchanged, Waiting], [false, false]), "already");
    assert_eq!(of([Reverted, Unchanged], [true, true]), "undone");
}
