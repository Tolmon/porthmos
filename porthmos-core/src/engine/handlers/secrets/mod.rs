use super::super::{Engine, Internal};
use crate::{local_data, tasks::Scope};

impl Engine {
    pub(crate) fn start_keyring_probe(&self) {
        let (secrets, internal) = (self.secrets.clone(), self.internal.clone());
        let paths = self.host.paths.clone();
        self.tasks.spawn("keyring-probe", Scope::Background, move |_| async move {
            let available = secrets.probe().await;
            let _ = internal.send(Internal::KeyringProbed { available });
            let found = local_data::find_key(&secrets, paths, false).await;
            let _ = internal.send(Internal::DataKeyFound { found, start_over: false });
        });
    }
}

#[cfg(test)]
mod tests;
