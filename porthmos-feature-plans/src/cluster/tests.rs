use super::*;

/// The join step's shell, run for real on a file of the test's own.
#[cfg(target_os = "linux")]
mod join_step {
    use std::{
        fs,
        io::Write,
        process::{Command as Process, Stdio},
    };

    use super::*;

    /// Runs a command of the join step for real, on a file of the test's own.
    fn sh(script: &str, file: &std::path::Path, input: &str) -> bool {
        let script = script.replace("/etc/rancher/k3s/config.yaml", file.to_str().unwrap());
        let script = script.replace("/etc/rancher/k3s", file.parent().unwrap().to_str().unwrap());
        let mut child =
            Process::new("sh").args(["-c", &script]).stdin(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        // A script that refuses may close its input first.
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        child.wait().unwrap().success()
    }

    #[test]
    fn the_join_step_keeps_other_settings_and_its_undo_takes_out_only_its_own() {
        let blueprint = join("10.0.0.11").unwrap();
        let step = &blueprint.steps()[0];
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.yaml");

        for before in [None, Some("node-name: worker-1")] {
            if let Some(text) = before {
                fs::write(&file, text).unwrap();
            }
            assert!(!sh(&step.check, &file, ""));
            assert!(!sh(&step.action, &file, ""), "no token, no change");
            assert!(sh(&step.action, &file, "K10abc::server:def\n"));
            assert!(sh(&step.check, &file, "") && sh(&step.verify, &file, ""));
            let written = fs::read_to_string(&file).unwrap();
            assert!(written.ends_with("server: https://10.0.0.11:6443\ntoken: K10abc::server:def\n"), "{written}");
            assert!(!sh(&step.action, &file, "other\n"), "a server or token already there is left alone");
            assert!(sh(step.reverse.as_deref().unwrap(), &file, ""));
            assert_eq!(fs::read_to_string(&file).ok(), before.map(|text| format!("{text}\n")));
        }
    }
}

#[test]
fn a_cluster_is_the_server_and_then_each_agent_joining_it() {
    let agents = ["b".to_string(), "c".to_string()];
    let parts = cluster("a", "10.0.0.11", &agents).unwrap();
    let order: Vec<(&str, &str, bool)> =
        parts.iter().map(|part| (part.connection.as_str(), part.blueprint.name(), part.takes_token)).collect();
    let join = |name| (name, "k3s-join", true);
    let agent = |name| (name, "k3s-agent", false);
    assert_eq!(order, [("a", "k3s-server", false), join("b"), agent("b"), join("c"), agent("c")]);
    // The token is in no command.
    assert!(parts.iter().flat_map(|part| part.blueprint.steps()).all(|step| !step.action.contains("node-token")));

    let refused = |server: &str, address: &str, agents: &[String]| cluster(server, address, agents).is_err();
    assert!(refused("a", "10.0.0.11", &[]));
    assert!(refused("b", "10.0.0.11", &agents));
    assert!(refused("a", "10.0.0.11", &["b".into(), "b".into()]));
    for address in ["", "a b", "x';reboot;'", "-x", "$(id)", "h/1"] {
        assert!(refused("a", address, &agents), "{address}");
    }
}

#[test]
fn the_node_listing_is_read_by_its_columns() {
    let listed = nodes("a   Ready      control-plane   5m   v1.37.4+k3s1\nb   NotReady   <none>  4m  v1.37.4+k3s1\n\n");
    let got: Vec<_> =
        listed.iter().map(|node| (node.name.as_str(), node.status.as_str(), node.roles.as_str())).collect();
    assert_eq!(got, [("a", "Ready", "control-plane"), ("b", "NotReady", "<none>")]);
    assert_eq!(listed[0].version, "v1.37.4+k3s1");
}
