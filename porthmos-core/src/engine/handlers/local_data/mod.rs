use super::super::{Engine, Event, Internal};
use crate::{
    Severity, conversations, i18n,
    local_data::{self, DataKey, Protection, audit},
    secrets::DataKeyFound,
    tasks::Scope,
};

impl Engine {
    pub(crate) fn data_key_found(&mut self, found: DataKeyFound, start_over: bool) {
        let data = self.history.store.data();
        let key = match found {
            DataKeyFound::Key(key) => key,
            other => {
                let locked = local_data::sealed_data(&self.host.paths);
                data.set(if locked { Protection::Locked } else { Protection::Plain });
                if let DataKeyFound::NoKeyring(cause) = &other {
                    tracing::warn!("no data key: {cause}");
                }
                let text = if locked { "local_data.locked" } else { "local_data.plain" };
                self.report(Severity::Warning, i18n::text(text));
                self.emit(Event::LocalDataUnreadable(locked));
                return;
            }
        };
        data.set(Protection::Sealed(key.clone()));
        let mut unreadable = false;
        if start_over && let Err(error) = self.set_unreadable_aside(&key) {
            self.report(Severity::Warning, i18n::text_with("local_data.failed", &[("cause", &error)]));
        }
        if let Err(error) = self.history.store.unlock(&key) {
            unreadable = !self.history.store.is_writable();
            let cause = format!("{error:#}");
            self.report(Severity::Warning, i18n::text_with("local_data.failed", &[("cause", &cause)]));
        }
        self.publish_history();
        self.emit(Event::LocalDataUnreadable(unreadable));
        let paths = self.host.paths.clone();
        let internal = self.internal.clone();
        self.tasks.spawn("seal-local-data", Scope::Background, move |_| async move {
            let work = move || {
                let mut problems = conversations::encrypt_all(&paths.conversations_dir(), &key);
                if let Err(error) = audit::encrypt(&paths.audit_file(), &key) {
                    problems.push(format!("{error:#}"));
                }
                problems
            };
            let problems = tokio::task::spawn_blocking(work).await.unwrap_or_else(|error| vec![error.to_string()]);
            let _ = internal.send(Internal::LocalDataSealed { problems });
        });
    }

    fn set_unreadable_aside(&mut self, key: &DataKey) -> Result<(), String> {
        let text = |error: anyhow::Error| format!("{error:#}");
        let sealed = self.history.store.sealed_path();
        if sealed.exists() && key.read(&sealed, "history").is_err() {
            local_data::set_aside(&sealed).map_err(text)?;
        }
        self.history.store.start_over();
        conversations::set_unreadable_aside(&self.host.paths.conversations_dir(), key).map_err(text)
    }

    pub(crate) fn local_data_sealed(&mut self, problems: Vec<String>) {
        if let Some(cause) = problems.first() {
            for problem in &problems {
                tracing::warn!("sealing local data: {problem}");
            }
            self.report(Severity::Warning, i18n::text_with("local_data.failed", &[("cause", cause)]));
        }
    }

    pub(crate) fn start_over_local_data(&mut self) {
        let (secrets, internal) = (self.secrets.clone(), self.internal.clone());
        let paths = self.host.paths.clone();
        self.tasks.spawn("start-over-local-data", Scope::Background, move |_| async move {
            let found = local_data::find_key(&secrets, paths, true).await;
            let _ = internal.send(Internal::DataKeyFound { found, start_over: true });
        });
    }
}

#[cfg(test)]
mod tests;
