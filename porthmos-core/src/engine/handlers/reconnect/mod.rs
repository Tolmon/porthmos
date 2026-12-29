use crate::i18n;
#[cfg(test)]
pub(crate) use porthmos_connections::reconnect::RETRY_DELAYS;
pub(crate) use porthmos_connections::reconnect::ReconnectState;

use super::super::{Engine, Internal, SessionId};
use crate::{Severity, tasks::Scope};

impl Engine {
    pub(crate) fn begin_reconnect(&mut self, name: String) {
        if self.reconnect.enabled && self.reconnect.attempt(&name).is_none() {
            self.schedule_reconnect(name, 0);
        }
    }

    fn schedule_reconnect(&mut self, name: String, attempt: u32) {
        let Some(delay) = self.reconnect.schedule(&name, attempt) else {
            self.report(Severity::Warning, i18n::text_with("reconnect.gave_up", &[("name", &name)]));
            return;
        };
        let internal = self.internal.clone();
        self.tasks.spawn("reconnect-timer", Scope::Background, move |_| async move {
            tokio::time::sleep(delay).await;
            let _ = internal.send(Internal::ReconnectDue { name, attempt });
        });
    }

    pub(crate) fn set_reconnect(&mut self, enabled: bool) {
        self.reconnect.set_enabled(enabled);
    }

    pub(crate) fn reconnect_due(&mut self, name: String, attempt: u32) {
        if self.reconnect.attempt(&name) != Some(attempt) {
            return;
        }
        let live = self.book.sessions.iter().find(|(_, live)| live.name == name).map(|(&session, _)| session);
        match live {
            Some(session) if self.book.lost_sessions.contains(&session) => self.disconnect(session),
            Some(_) => {
                self.reconnect.forget(&name);
                return;
            }
            None => {}
        }
        if self.book.connecting.contains(&name) {
            self.reconnect.forget(&name);
            return;
        }
        self.info(i18n::text_with("reconnect.trying", &[("name", &name)]));
        self.connect(&name);
        if !self.book.connecting.contains(&name) {
            self.reconnect.forget(&name);
        }
    }

    pub(crate) fn reconnect_succeeded(&mut self, name: &str) {
        if self.reconnect.forget(name) {
            self.info(i18n::text_with("reconnect.done", &[("name", name)]));
        }
    }

    pub(crate) fn reconnect_failed(&mut self, name: &str, retryable: bool) {
        let Some(attempt) = self.reconnect.attempt(name) else {
            return;
        };
        if retryable {
            self.schedule_reconnect(name.to_string(), attempt + 1);
        } else {
            self.reconnect.forget(name);
        }
    }

    pub(crate) fn stop_reconnecting(&mut self, name: &str) {
        self.reconnect.forget(name);
    }

    pub(crate) fn stop_reconnecting_session(&mut self, session: SessionId) {
        if let Some(name) = self.book.sessions.get(&session).map(|live| live.name.clone()) {
            self.reconnect.forget(&name);
        }
    }
}

#[cfg(test)]
mod tests;
