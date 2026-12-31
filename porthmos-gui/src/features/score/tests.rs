use porthmos_core::{Command, Envelope};
use porthmos_feature_score::{
    Area, AreaReport, Job, Problem, Reason, Refusal, Schedule, ScoreCommand, Scored, State, Tool,
};

use super::view::{plan, verdict};
use super::*;
use crate::features::Effect;

fn shell(active: &str) -> Shell<'static, ()> {
    Shell::new(vec!["web".into(), "db".into()], Some(active.into()), &[])
}

/// The requests a message sent to the engine.
fn sent(score: &mut Score, message: Message) -> Vec<(u64, String)> {
    let mut shell = shell("web");
    let _: Task<Message> = score.update(&mut shell, message);
    let effects: Vec<Effect<()>> = shell.into_effects(|()| ());
    effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Command(Command::Feature(envelope)) => match envelope.payload::<ScoreCommand>()? {
                ScoreCommand::Check { run, connection } => Some((*run, connection.clone())),
                ScoreCommand::Checked(_) => None,
            },
            _ => None,
        })
        .collect()
}

fn answer(score: &mut Score, run: u64) {
    let scored = Scored { run, result: Err(Refusal::NotLinux) };
    let _ = score.event(&mut shell("web"), &Envelope::new(SCORE_ID, scored));
}

#[test]
fn an_answer_is_shown_only_for_the_server_and_request_it_belongs_to() {
    let mut score = Score::default();
    assert_eq!(sent(&mut score, Message::Refresh), [(1, "web".to_string())]);
    assert!(score.waiting());
    assert_eq!(sent(&mut score, Message::Connection("db".into())), [(2, "db".to_string())]);
    answer(&mut score, 1);
    assert!(score.current().is_none(), "a late answer about another server");
    answer(&mut score, 2);
    assert!(score.current().is_some() && !score.waiting());
}

#[test]
fn only_an_area_read_in_full_says_no_problem() {
    let fine = porthmos_core::i18n::text("gui.score.no_problem");
    let says = |state| {
        let area = AreaReport { area: Area::Certificates, state, findings: Vec::new(), read: 1, jobs: Vec::new() };
        verdict(&area).contains(&fine)
    };
    assert!(says(State::Checked));
    for state in [State::Partial(Reason::Sockets), State::Unknown(Reason::NoCertificates)] {
        assert!(!says(state), "{state:?}");
    }
}

#[test]
fn every_problem_has_a_plan_and_ssh_plans_show_their_setting() {
    let ssh = plan(&Problem::PasswordLogin);
    assert!(ssh.contains("PasswordAuthentication no") && ssh.contains("sshd -t"), "{ssh}");
    let port = plan(&Problem::Port { port: 6379, service: "Redis", udp: false });
    let certificate = plan(&Problem::Expired(vec!["/a".into()]));
    assert!(port != certificate && !port.contains("gui.") && !certificate.contains("gui."));
}

#[test]
fn a_found_backup_job_is_listed_and_never_called_fine() {
    let jobs = vec![Job { tool: Tool::Borg, schedule: Schedule::UserCron }];
    let area = AreaReport { area: Area::Backups, state: State::Checked, findings: Vec::new(), read: 1, jobs };
    let lines = verdict(&area);
    assert!(lines[0].contains("borg") && !lines.join(" ").contains("gui."), "{lines:?}");
    assert!(!lines.contains(&porthmos_core::i18n::text("gui.score.no_problem")));
    assert!(plan(&Problem::NoBackupJob).contains("restic"));
}
