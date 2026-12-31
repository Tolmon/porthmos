//! Kubernetes, engine half: look at a cluster that already exists, with a kubeconfig kept sealed on this computer.
//! `kubectl` runs on the chosen SSH server and reads the kubeconfig from its standard input, so it is never in a
//! command line or a file there. Read only: no command here changes the cluster.
//!
//! A kubeconfig can make `kubectl` run programs and read files, so one that does is not used until the owner says so.
//!
//! Everything in a reply that came from the cluster is untrusted text.

mod cluster;
mod feature;
mod store;

use porthmos_kernel::FeatureId;
use zeroize::Zeroizing;

pub use cluster::{Event, Namespace, Overview, Risk, Workload};
pub use feature::KubernetesFeature;

pub const ID: FeatureId = FeatureId("kubernetes");

/// A kubeconfig is a few certificates; anything near this is not one.
pub const MAX_KUBECONFIG_BYTES: usize = 256 * 1024;

/// The text of a kubeconfig: a credential. It has no `Debug` that shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Kubeconfig(Zeroizing<String>);

impl Kubeconfig {
    pub fn new(text: Zeroizing<String>) -> Option<Self> {
        (!text.trim().is_empty() && text.len() <= MAX_KUBECONFIG_BYTES).then_some(Self(text))
    }
}

impl std::fmt::Debug for Kubeconfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Kubeconfig(..)")
    }
}

/// What the desktop asks the engine half to do. `run` names a request, so a late answer is told apart.
pub enum KubeCommand {
    /// Keep this kubeconfig for the connection, then load the cluster.
    Add {
        run: u64,
        connection: String,
        kubeconfig: Kubeconfig,
    },
    /// `namespace` of `None` is all of them.
    Load {
        run: u64,
        connection: String,
        namespace: Option<String>,
    },
    /// The owner saw what the kubeconfig runs and reads, and allows it; then load.
    Allow {
        run: u64,
        connection: String,
        namespace: Option<String>,
    },
    Logs {
        run: u64,
        connection: String,
        namespace: String,
        pod: String,
    },
    Forget {
        run: u64,
        connection: String,
    },
    /// The end of a task (sent by the feature to itself).
    Done(Answer),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub run: u64,
    pub reply: Reply,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Cluster(Result<Cluster, Refusal>),
    Logs(Result<Vec<String>, Refusal>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cluster {
    /// No kubeconfig is kept for this connection.
    Missing,
    /// The kubeconfig runs or reads something and was not allowed yet. Nothing was run.
    Consent(Vec<Risk>),
    Loaded(Box<Overview>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    NotConnected,
    NoKubectl,
    /// `kubectl` could not read the file as a kubeconfig.
    BadKubeconfig,
    /// Saved kubeconfigs exist and can't be opened.
    Locked,
    /// The answer is larger than one command may return.
    TooLarge,
    /// The first line of what `kubectl` or the connection said.
    Failed(String),
    Unreadable,
}
