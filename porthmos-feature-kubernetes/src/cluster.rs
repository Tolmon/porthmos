//! The `kubectl` commands and the reading of their answers.

use porthmos_exec::{Command, CommandOutput, Exec, ExecErrorCode};
use serde_json::Value;

use crate::{Kubeconfig, Refusal};

const LOG_TAIL: usize = 500;
const COMMAND_NOT_FOUND: u32 = 127;
/// The longest line of `kubectl`'s own complaint that is passed on.
const COMPLAINT_CHARS: usize = 300;

const KINDS: &str = "deployments.apps,statefulsets.apps,daemonsets.apps,jobs.batch,cronjobs.batch,pods";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Risk {
    /// A program `kubectl` would start on the server to log in.
    Runs(String),
    /// A file of the server `kubectl` would read and may send to the cluster.
    Reads(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Namespace {
    pub name: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workload {
    pub kind: String,
    pub namespace: String,
    pub name: String,
    pub state: String,
    pub restarts: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub time: String,
    pub warning: bool,
    pub namespace: String,
    pub object: String,
    pub reason: String,
    pub message: String,
    pub count: u64,
}

/// What the cluster said. Each list fails on its own: an account may be allowed one and not another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overview {
    pub context: String,
    pub server: String,
    pub namespace: Option<String>,
    pub namespaces: Result<Vec<Namespace>, Refusal>,
    pub workloads: Result<Vec<Workload>, Refusal>,
    pub events: Result<Vec<Event>, Refusal>,
    /// What `kubectl` complained about while still listing something.
    pub partial: Vec<String>,
    /// False when this computer has no keyring, so the kubeconfig is gone when Porthmos closes.
    pub saved: bool,
}

pub(crate) struct View {
    pub context: String,
    pub server: String,
    pub context_namespace: Option<String>,
    pub risks: Vec<Risk>,
}

/// A name Kubernetes accepts. Nothing else may reach the command line.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 253
        && !name.starts_with('-')
        && name.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-.".contains(&byte))
}

/// The kubeconfig goes through `cat` so that `/dev/stdin` is a pipe: sshd may hand a socket, which can't be opened.
fn command(arguments: &str) -> Command {
    Command::shell(format!(
        "sh -c 'k=kubectl; command -v kubectl >/dev/null 2>&1 || {{ command -v k3s >/dev/null 2>&1 && k=\"k3s kubectl\"; }}; \
         cat | $k --kubeconfig /dev/stdin --request-timeout=20s {arguments}'"
    ))
}

fn complaint(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let line = text.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or_default();
    line.trim().chars().take(COMPLAINT_CHARS).collect()
}

async fn run(exec: &dyn Exec, kubeconfig: &Kubeconfig, arguments: &str) -> Result<CommandOutput, Refusal> {
    let output =
        exec.run_with_input(&command(arguments), kubeconfig.0.as_bytes()).await.map_err(
            |error| match ExecErrorCode::of(&error) {
                Some(ExecErrorCode::OutputTooLarge) => Refusal::TooLarge,
                _ => Refusal::Failed(error.code.to_string()),
            },
        )?;
    match output.status {
        Some(COMMAND_NOT_FOUND) => Err(Refusal::NoKubectl),
        _ => Ok(output),
    }
}

fn text(value: &Value, path: &str) -> String {
    value.pointer(path).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn number(value: &Value, path: &str) -> u64 {
    value.pointer(path).and_then(Value::as_u64).unwrap_or_default()
}

fn array<'a>(value: &'a Value, path: &str) -> &'a [Value] {
    value.pointer(path).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

/// Asks `kubectl` itself what the file says, so nothing it would act on is missed. `config view` runs nothing.
pub(crate) async fn view(exec: &dyn Exec, kubeconfig: &Kubeconfig) -> Result<View, Refusal> {
    let output = run(exec, kubeconfig, "config view -o json").await?;
    // Its complaint may quote the file, so it is not passed on.
    if output.status != Some(0) {
        return Err(Refusal::BadKubeconfig);
    }
    read_view(&output.stdout)
}

pub(crate) fn read_view(json: &[u8]) -> Result<View, Refusal> {
    let config: Value = serde_json::from_slice(json).map_err(|_| Refusal::Unreadable)?;
    let current = text(&config, "/current-context");
    let named = |list: &str, name: &str| array(&config, list).iter().find(|item| item["name"] == name);
    let context = named("/contexts", &current).ok_or(Refusal::BadKubeconfig)?;
    let server = named("/clusters", &text(context, "/context/cluster"))
        .map(|cluster| text(cluster, "/cluster/server"))
        .unwrap_or_default();
    let namespace = text(context, "/context/namespace");

    let mut risks = Vec::new();
    let mut reads = |value: &Value, path: &str| {
        let file = text(value, path);
        if !file.is_empty() {
            risks.push(Risk::Reads(file));
        }
    };
    for cluster in array(&config, "/clusters") {
        reads(cluster, "/cluster/certificate-authority");
    }
    for user in array(&config, "/users") {
        for field in ["/user/client-certificate", "/user/client-key", "/user/tokenFile"] {
            reads(user, field);
        }
    }
    for user in array(&config, "/users") {
        let program = text(user, "/user/exec/command");
        if !program.is_empty() {
            let arguments = array(user, "/user/exec/args").iter().filter_map(Value::as_str);
            risks.push(Risk::Runs(std::iter::once(program.as_str()).chain(arguments).collect::<Vec<_>>().join(" ")));
        }
        if let Some(provider) = user.pointer("/user/auth-provider") {
            let program = text(provider, "/config/cmd-path");
            risks.push(Risk::Runs(format!("{} {program}", text(provider, "/name")).trim().to_string()));
        }
    }
    Ok(View { context: current, server, context_namespace: Some(namespace).filter(|name| valid_name(name)), risks })
}

/// The items of a list answer. A failed command that still listed something returns both.
fn items(output: CommandOutput) -> Result<(Vec<Value>, Option<String>), Refusal> {
    let ok = output.status == Some(0);
    let list = serde_json::from_slice::<Value>(&output.stdout).ok();
    let items = list.and_then(|mut list| match list.get_mut("items")?.take() {
        Value::Array(items) => Some(items),
        _ => None,
    });
    match items {
        Some(items) if ok => Ok((items, None)),
        Some(items) if !items.is_empty() => Ok((items, Some(complaint(&output.stderr)))),
        None if ok => Err(Refusal::Unreadable),
        _ => Err(Refusal::Failed(complaint(&output.stderr))),
    }
}

async fn list<T>(
    exec: &dyn Exec, kubeconfig: &Kubeconfig, arguments: String, read: fn(&[Value]) -> Vec<T>,
) -> (Result<Vec<T>, Refusal>, Option<String>) {
    match run(exec, kubeconfig, &arguments).await.and_then(items) {
        Ok((found, partial)) => (Ok(read(&found)), partial),
        Err(refusal) => (Err(refusal), None),
    }
}

pub(crate) async fn overview(
    exec: &dyn Exec, kubeconfig: &Kubeconfig, view: View, namespace: Option<String>, saved: bool,
) -> Overview {
    let (namespaces, first) = list(exec, kubeconfig, "get namespaces -o json".into(), namespaces).await;
    // An account that may not list namespaces can usually still read its own.
    let namespace =
        namespace.filter(|name| valid_name(name)).or_else(|| view.context_namespace.filter(|_| namespaces.is_err()));
    let scope = match &namespace {
        Some(name) => format!("-n {name}"),
        None => "--all-namespaces".to_string(),
    };
    let ((workloads, second), (events, third)) = tokio::join!(
        list(exec, kubeconfig, format!("get {KINDS} {scope} -o json"), workloads),
        list(exec, kubeconfig, format!("get events {scope} -o json"), events),
    );
    let partial = [first, second, third].into_iter().flatten().collect();
    Overview { context: view.context, server: view.server, namespace, namespaces, workloads, events, partial, saved }
}

pub(crate) async fn logs(
    exec: &dyn Exec, kubeconfig: &Kubeconfig, namespace: &str, pod: &str,
) -> Result<Vec<String>, Refusal> {
    if !valid_name(namespace) || !valid_name(pod) {
        return Err(Refusal::Unreadable);
    }
    let arguments = format!("logs -n {namespace} {pod} --all-containers=true --prefix=true --tail={LOG_TAIL}");
    let output = run(exec, kubeconfig, &arguments).await?;
    if output.status != Some(0) && output.stdout.is_empty() {
        return Err(Refusal::Failed(complaint(&output.stderr)));
    }
    Ok(String::from_utf8_lossy(&output.stdout).lines().map(str::to_string).collect())
}

pub(crate) fn namespaces(items: &[Value]) -> Vec<Namespace> {
    items
        .iter()
        .map(|item| Namespace { name: text(item, "/metadata/name"), status: text(item, "/status/phase") })
        .collect()
}

pub(crate) fn workloads(items: &[Value]) -> Vec<Workload> {
    items
        .iter()
        .map(|item| {
            let kind = text(item, "/kind");
            let mut restarts = 0;
            let of = |ready: &str, wanted: &str| format!("{}/{}", number(item, ready), number(item, wanted));
            let state = match kind.as_str() {
                "Deployment" | "StatefulSet" => of("/status/readyReplicas", "/spec/replicas"),
                "DaemonSet" => of("/status/numberReady", "/status/desiredNumberScheduled"),
                "Job" => of("/status/succeeded", "/spec/completions"),
                "CronJob" => text(item, "/spec/schedule"),
                _ => {
                    let containers = array(item, "/status/containerStatuses");
                    restarts = containers.iter().map(|one| number(one, "/restartCount")).sum();
                    let ready = containers.iter().filter(|one| one["ready"] == true).count();
                    // Why a container waits or stopped says more than the pod's phase.
                    let why = containers.iter().find_map(|one| {
                        ["/state/waiting/reason", "/state/terminated/reason"]
                            .iter()
                            .map(|path| text(one, path))
                            .find(|reason| !reason.is_empty() && reason != "Completed")
                    });
                    let phase = why.unwrap_or_else(|| text(item, "/status/phase"));
                    format!("{phase} {ready}/{}", array(item, "/spec/containers").len())
                }
            };
            let namespace = text(item, "/metadata/namespace");
            Workload { kind, namespace, name: text(item, "/metadata/name"), state, restarts }
        })
        .collect()
}

/// Newest first.
pub(crate) fn events(items: &[Value]) -> Vec<Event> {
    let mut events: Vec<Event> = items
        .iter()
        .map(|item| {
            let time = ["/series/lastObservedTime", "/lastTimestamp", "/eventTime", "/metadata/creationTimestamp"]
                .iter()
                .map(|path| text(item, path))
                .find(|time| !time.is_empty())
                .unwrap_or_default();
            Event {
                time,
                warning: item["type"] == "Warning",
                namespace: text(item, "/metadata/namespace"),
                object: format!("{}/{}", text(item, "/involvedObject/kind"), text(item, "/involvedObject/name")),
                reason: text(item, "/reason"),
                message: text(item, "/message"),
                count: number(item, "/series/count").max(number(item, "/count")).max(1),
            }
        })
        .collect();
    events.sort_by(|a, b| b.time.cmp(&a.time));
    events
}
