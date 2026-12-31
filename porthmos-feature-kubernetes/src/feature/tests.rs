use std::sync::Arc;

use porthmos_connections::secrets::{DATA_KEY_ACCOUNT, Secrets, TestBackend};
use porthmos_exec::{Command, CommandOutput, FakeExec, Invocation};
use porthmos_storage::seal::DataKey;
use zeroize::Zeroizing;

use super::*;
use crate::Risk;

const SECRET: &str = "s3cr3t-token";

/// Trimmed `kubectl config view -o json` of a kubeadm admin file, which redacts the certificate data.
const PLAIN_VIEW: &str = r#"{"kind":"Config","apiVersion":"v1",
 "clusters":[{"name":"kubernetes","cluster":{"server":"https://10.0.0.1:6443","certificate-authority-data":"DATA+OMITTED"}}],
 "users":[{"name":"admin","user":{"client-certificate-data":"DATA+OMITTED","client-key-data":"DATA+OMITTED"}}],
 "contexts":[{"name":"admin@kubernetes","context":{"cluster":"kubernetes","user":"admin"}}],
 "current-context":"admin@kubernetes"}"#;

/// The same of a file that logs in through a program and reads a token file.
const EXEC_VIEW: &str = r#"{"clusters":[{"name":"eks","cluster":{"server":"https://eks.example"}}],
 "users":[{"name":"u","user":{"tokenFile":"/etc/shadow",
   "exec":{"command":"aws","args":["eks","get-token","--cluster-name","prod"]}}}],
 "contexts":[{"name":"prod","context":{"cluster":"eks","user":"u","namespace":"web"}}],"current-context":"prod"}"#;

const NAMESPACES: &str = r#"{"items":[{"kind":"Namespace","metadata":{"name":"default"},"status":{"phase":"Active"}},
 {"kind":"Namespace","metadata":{"name":"web"},"status":{"phase":"Active"}}]}"#;

const WORKLOADS: &str = r#"{"items":[
 {"kind":"Deployment","metadata":{"name":"api","namespace":"web"},"spec":{"replicas":3},"status":{"readyReplicas":2}},
 {"kind":"CronJob","metadata":{"name":"backup","namespace":"web"},"spec":{"schedule":"0 2 * * *"},"status":{}},
 {"kind":"Pod","metadata":{"name":"api-7d4b9-x2x","namespace":"web"},
  "spec":{"containers":[{"name":"api"},{"name":"proxy"}]},
  "status":{"phase":"Running","containerStatuses":[
   {"ready":true,"restartCount":0,"state":{"running":{}}},
   {"ready":false,"restartCount":7,"state":{"waiting":{"reason":"CrashLoopBackOff"}}}]}}]}"#;

const EVENTS: &str = r#"{"items":[
 {"type":"Normal","reason":"Pulled","message":"Container image pulled","metadata":{"namespace":"web"},
  "involvedObject":{"kind":"Pod","name":"api-7d4b9-x2x"},"lastTimestamp":"2026-05-01T10:00:00Z","count":1},
 {"type":"Warning","reason":"BackOff","message":"Back-off restarting failed container","metadata":{"namespace":"web"},
  "involvedObject":{"kind":"Pod","name":"api-7d4b9-x2x"},"eventTime":"2026-05-01T11:00:00.000000Z"}]}"#;

fn line(command: &Command) -> String {
    match &command.invocation {
        Invocation::Shell(line) => line.clone(),
        Invocation::Program { .. } => panic!("not a shell line"),
    }
}

fn answered(status: u32, stdout: &str, stderr: &str) -> CommandOutput {
    CommandOutput { stdout: stdout.into(), stderr: stderr.into(), status: Some(status) }
}

fn cluster(view: &'static str) -> Arc<FakeExec> {
    let exec = FakeExec::new();
    exec.respond_with(move |command| {
        let line = line(command);
        let body = if line.contains("config view") {
            view
        } else if line.contains("get namespaces") {
            NAMESPACES
        } else if line.contains("get events") {
            EVENTS
        } else if line.contains("get deployments") {
            WORKLOADS
        } else {
            "[pod/api/api] started\n[pod/api/api] \u{1b}[31mfailed\n"
        };
        Ok(answered(0, body, ""))
    });
    exec
}

fn kubeconfig() -> Kubeconfig {
    Kubeconfig::new(Zeroizing::new(format!("users:\n- user:\n    token: {SECRET}\n"))).unwrap()
}

fn keyring() -> Secrets {
    let backend = TestBackend::new();
    backend.put(DATA_KEY_ACCOUNT, &DataKey::random().unwrap().to_hex());
    Secrets::new(Some(Arc::new(backend)))
}

fn loaded(cluster: Cluster) -> crate::Overview {
    match cluster {
        Cluster::Loaded(overview) => *overview,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_cluster_is_listed_and_the_kubeconfig_only_travels_on_standard_input() {
    let folder = tempfile::tempdir().unwrap();
    let secrets = keyring();
    let store = Store::new(folder.path(), secrets.clone());
    let exec = cluster(PLAIN_VIEW);
    let overview = loaded(add(&store, exec.as_ref(), "web", kubeconfig()).await.unwrap());
    assert_eq!(overview.server, "https://10.0.0.1:6443");
    assert!(overview.saved && overview.partial.is_empty());
    assert_eq!(overview.namespaces.unwrap().len(), 2);
    let workloads = overview.workloads.unwrap();
    assert_eq!(workloads[0].state, "2/3");
    assert_eq!(workloads[1].state, "0 2 * * *");
    assert_eq!((workloads[2].state.as_str(), workloads[2].restarts), ("CrashLoopBackOff 1/2", 7));
    let events = overview.events.unwrap();
    assert_eq!((events[0].reason.as_str(), events[0].warning), ("BackOff", true));

    let lines = logs(&store, exec.as_ref(), "web", "web", "api-7d4b9-x2x").await.unwrap();
    assert_eq!(lines.len(), 2);
    for call in exec.calls() {
        assert!(!line(&call.command).contains(SECRET));
        assert!(line(&call.command).contains("--kubeconfig /dev/stdin"));
        assert!(String::from_utf8(call.input).unwrap().contains(SECRET));
    }

    // Sealed on disk, and read back by the next run of Porthmos.
    let file = std::fs::read(folder.path().join("kubeconfigs.enc")).unwrap();
    assert!(!String::from_utf8_lossy(&file).contains(SECRET));
    let again = Store::new(folder.path(), secrets);
    loaded(load(&again, exec.as_ref(), "web", Some("web".into()), false).await.unwrap());
    assert!(exec.calls().iter().any(|call| line(&call.command).contains("get events -n web ")));
    assert_eq!(load(&again, exec.as_ref(), "db", None, false).await, Ok(Cluster::Missing));
}

#[tokio::test]
async fn nothing_that_would_run_a_program_is_used_before_the_owner_allows_it() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path(), keyring());
    let exec = cluster(EXEC_VIEW);
    let risks = vec![Risk::Reads("/etc/shadow".into()), Risk::Runs("aws eks get-token --cluster-name prod".into())];
    assert_eq!(add(&store, exec.as_ref(), "web", kubeconfig()).await, Ok(Cluster::Consent(risks)));
    assert!(logs(&store, exec.as_ref(), "web", "web", "api").await.is_err());
    assert!(exec.calls().iter().all(|call| line(&call.command).contains("config view")), "only the view ran");
    loaded(load(&store, exec.as_ref(), "web", None, true).await.unwrap());
    loaded(load(&store, exec.as_ref(), "web", None, false).await.unwrap());
}

#[tokio::test]
async fn without_a_keyring_nothing_is_written() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path(), Secrets::new(None));
    let overview = loaded(add(&store, cluster(PLAIN_VIEW).as_ref(), "web", kubeconfig()).await.unwrap());
    assert!(!overview.saved);
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn saved_kubeconfigs_without_their_key_are_left_alone() {
    let folder = tempfile::tempdir().unwrap();
    add(&Store::new(folder.path(), keyring()), cluster(PLAIN_VIEW).as_ref(), "web", kubeconfig()).await.unwrap();
    let before = std::fs::read(folder.path().join("kubeconfigs.enc")).unwrap();
    let other = Store::new(folder.path(), keyring());
    let added = add(&other, cluster(PLAIN_VIEW).as_ref(), "db", kubeconfig()).await;
    assert_eq!(added, Err(Refusal::Locked));
    assert_eq!(std::fs::read(folder.path().join("kubeconfigs.enc")).unwrap(), before);
}

#[tokio::test]
async fn refusals_are_told_apart_and_a_file_kubectl_cannot_read_is_not_kept() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path(), keyring());
    for (status, expected) in [(127, Refusal::NoKubectl), (1, Refusal::BadKubeconfig)] {
        let exec = FakeExec::new();
        exec.push(Ok(answered(status, "", "error: yaml: line 3")));
        assert_eq!(add(&store, exec.as_ref(), "web", kubeconfig()).await, Err(expected));
    }
    assert_eq!(load(&store, FakeExec::new().as_ref(), "web", None, false).await, Ok(Cluster::Missing));
}

#[tokio::test]
async fn a_list_the_account_may_not_read_does_not_hide_the_others() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path(), keyring());
    let exec = FakeExec::new();
    exec.respond_with(|command| {
        let line = line(command);
        Ok(if line.contains("config view") {
            answered(0, &EXEC_VIEW.replace("\"tokenFile\":\"/etc/shadow\",", "").replace("\"exec\"", "\"x\""), "")
        } else if line.contains("get namespaces") {
            answered(1, r#"{"items":[]}"#, "Error from server (Forbidden): namespaces is forbidden")
        } else {
            answered(0, r#"{"items":[]}"#, "")
        })
    });
    let overview = loaded(add(&store, exec.as_ref(), "web", kubeconfig()).await.unwrap());
    assert!(matches!(overview.namespaces, Err(Refusal::Failed(ref why)) if why.contains("Forbidden")));
    // The context names a namespace, so that one is read.
    assert_eq!(overview.namespace.as_deref(), Some("web"));
    assert_eq!(overview.workloads, Ok(Vec::new()));
}

#[tokio::test]
async fn only_a_kubernetes_name_reaches_the_command_line() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path(), keyring());
    let exec = cluster(PLAIN_VIEW);
    add(&store, exec.as_ref(), "web", kubeconfig()).await.unwrap();
    for (namespace, pod) in [("web", "a';reboot;'"), ("-A", "api"), ("web", "$(id)")] {
        assert!(logs(&store, exec.as_ref(), "web", namespace, pod).await.is_err());
    }
    loaded(load(&store, exec.as_ref(), "web", Some("x'; id".into()), false).await.unwrap());
    assert!(
        exec.calls().iter().all(|call| !line(&call.command).contains("id'") && !line(&call.command).contains("reboot"))
    );
}

#[test]
fn a_kubeconfig_never_shows_itself() {
    assert!(!format!("{:?}", kubeconfig()).contains(SECRET));
    assert!(Kubeconfig::new(Zeroizing::new(" \n".into())).is_none());
}
