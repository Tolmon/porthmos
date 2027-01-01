use porthmos_exec::{CommandOutput, FakeExec};

use super::*;

#[test]
fn each_block_is_a_service_and_anything_else_fails_the_whole_list() {
    let two =
        "Id=b.service\nActiveState=failed\nSubState=failed\n\nSubState=running\nId=a.service\nActiveState=active\n";
    let found = parse(two).unwrap();
    assert_eq!(
        found.iter().map(|one| (one.name.as_str(), one.sub.as_str())).collect::<Vec<_>>(),
        [("a.service", "running"), ("b.service", "failed")]
    );
    assert_eq!(parse(""), Ok(Vec::new()));
    assert_eq!(parse("porthmos:no-systemd\n"), Err(ServiceRefusal::NoSystemd));
    for bad in ["motd: hello\n", "Id=a.service\n", "Id=a\nActiveState=x\nSubState=y\n", "Version=255\n"] {
        assert_eq!(parse(bad), Err(ServiceRefusal::Unreadable), "{bad}");
    }
    let many = "Id=a.service\nActiveState=active\nSubState=running\n\n".repeat(MAX_SERVICES + 1);
    assert_eq!(parse(&many), Err(ServiceRefusal::TooMany));
}

#[tokio::test]
async fn a_failed_command_is_not_an_empty_server() {
    let exec = FakeExec::new();
    exec.respond_with(|_| Ok(CommandOutput { stdout: Vec::new(), stderr: b"gone".to_vec(), status: Some(1) }));
    assert_eq!(services(exec.as_ref()).await, Err(ServiceRefusal::Unreadable));
}

/// The real script against a made-up unit folder and a `systemctl` that records what it was asked.
#[cfg(unix)]
#[test]
fn the_script_asks_only_to_show_the_unit_files_that_are_there() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let directory = tempfile::tempdir().unwrap();
    let units = directory.path().join("units");
    std::fs::create_dir_all(units.join("dir.service")).unwrap();
    for name in ["app.service", "-dash.service", "a $(reboot).service", "job@.service"] {
        std::fs::write(units.join(name), "").unwrap();
    }
    symlink("/dev/null", units.join("masked.service")).unwrap();
    symlink(units.join("app.service"), units.join("alias.service")).unwrap();
    let calls = directory.path().join("calls");
    let systemctl = directory.path().join("systemctl");
    std::fs::write(&systemctl, format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n", calls.display())).unwrap();
    std::fs::set_permissions(&systemctl, std::fs::Permissions::from_mode(0o755)).unwrap();

    let script =
        SCRIPT.replace("[ -d /run/systemd/system ] && ", "").replace("/etc/systemd/system", units.to_str().unwrap());
    let path = format!("{}:/usr/bin:/bin", directory.path().display());
    let status = std::process::Command::new("sh").arg("-c").arg(script).env("PATH", path).status().unwrap();
    assert!(status.success());
    let asked = std::fs::read_to_string(calls).unwrap();
    let mut asked: Vec<&str> = asked.lines().collect();
    assert_eq!(asked[..4], ["show", "--no-pager", "--property=Id,ActiveState,SubState", "--"]);
    asked[4..].sort_unstable();
    assert_eq!(asked[4..], ["-dash.service", "a $(reboot).service", "app.service"]);
}
