use porthmos_exec::{CommandOutput, FakeExec};

use super::*;

fn line(name: &str, labels: &str) -> String {
    format!("\"/{name}\"\t\"nginx:1\"\t\"running\"\t{labels}\n")
}

fn owner_of(labels: &str) -> Owner {
    parse(&line("web", labels)).unwrap()[0].owner.clone()
}

#[test]
fn the_labels_say_who_owns_a_container() {
    let ours = r#"{"io.porthmos.project":"shop","io.porthmos.environment":"prod","io.porthmos.app":"web","com.docker.compose.project":"x"}"#;
    let id = ManifestId { project: "shop".into(), environment: "prod".into(), name: "web".into() };
    assert_eq!(owner_of(ours), Owner::Porthmos(id));
    assert_eq!(owner_of("null"), Owner::Discovered);
    assert_eq!(owner_of(r#"{"maintainer":"a"}"#), Owner::Discovered);
    for key in MANAGED_ELSEWHERE {
        assert_eq!(owner_of(&format!("{{\"{key}\":\"a\"}}")), Owner::Other, "{key}");
    }
    assert_eq!(owner_of(r#"{"io.porthmos.app":"web"}"#), Owner::Unknown);
    assert_eq!(
        owner_of(r#"{"io.porthmos.project":"Shop!","io.porthmos.environment":"prod","io.porthmos.app":"web"}"#),
        Owner::Unknown
    );
    assert_eq!(owner_of("[1]"), Owner::Unknown);
}

#[test]
fn server_text_cannot_add_rows_or_columns() {
    let found = parse(&line("web", r#"{"a":"b\n\"/forged\"\t\"x\""}"#)).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(parse("\"/a\"\t\"b\"\t\"c\"\tnull\textra\n"), Err(Refusal::Unreadable));
    assert_eq!(parse("motd: hello\n"), Err(Refusal::Unreadable));
    assert_eq!(parse(&line("web", "null").repeat(MAX_CONTAINERS + 1)), Err(Refusal::TooMany));
    assert_eq!(parse(""), Ok(Vec::new()));
}

#[tokio::test]
async fn a_failed_command_is_not_an_empty_server() {
    let exec = FakeExec::new();
    exec.respond_with(|_| Ok(CommandOutput { stdout: Vec::new(), stderr: b"gone".to_vec(), status: Some(1) }));
    assert_eq!(list(exec.as_ref()).await, Err(Refusal::Unreadable));
}

/// The real script, with a `docker` that records how it was called: only reading commands are ever used.
#[cfg(unix)]
#[tokio::test]
async fn the_script_only_reads() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().unwrap();
    let docker = directory.path().join("docker");
    let calls = directory.path().join("calls");
    std::fs::write(
        &docker,
        format!(
            "#!/bin/sh\necho \"$1\" >> '{}'\ncase \"$1 $2\" in\n'ps -aq') echo abc;;\n'inspect --type') \
             printf '\"/web\"\\t\"nginx:1\"\\t\"exited\"\\tnull\\n';;\nesac\n",
            calls.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).unwrap();
    let script = format!("PATH='{}':$PATH\n{SCRIPT}", directory.path().display());
    let output =
        porthmos_exec::LocalExec.run_with_input(&Command::new("sh").arg("-s"), script.as_bytes()).await.unwrap();

    let found = parse(&String::from_utf8(output.stdout).unwrap()).unwrap();
    assert_eq!((found[0].name.as_str(), found[0].state.as_str()), ("web", "exited"));
    assert_eq!(std::fs::read_to_string(calls).unwrap(), "ps\nps\ninspect\n");
}
