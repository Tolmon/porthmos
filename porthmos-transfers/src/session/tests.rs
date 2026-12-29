use std::any::{Any, TypeId};

use porthmos_kernel::{Envelope, Message, OpenSession, Outbox, Services, Session, Severity, tasks::Tasks};

use super::*;

/// Session 1 is open, 2 is lost, 3 is closed, all of "srv"; only "srv" has a usable session, 1.
struct Sessions;

impl Services for Sessions {
    fn report(&self, _: Severity, _: Message) {}
    fn info(&self, _: Message) {}
    fn emit(&self, _: Envelope) {}
    fn outbox(&self) -> Outbox {
        Arc::new(|_| {})
    }
    fn tasks(&self) -> &Tasks {
        unreachable!("no task is started")
    }
    fn session_for(&self, _: &str) -> Option<SessionId> {
        Some(2)
    }
    fn usable_session_for(&self, connection: &str) -> Option<SessionId> {
        (connection == "srv").then_some(1)
    }
    fn session(&self, session: SessionId) -> Option<Session> {
        let open = |lost| Some(OpenSession { host: "h".into(), lost });
        let open = match session {
            1 => open(false),
            2 => open(true),
            3 => None,
            _ => return None,
        };
        Some(Session { connection: "srv".into(), container: false, open })
    }
    fn capability(&self, _: SessionId, _: TypeId) -> Option<Box<dyn Any + Send>> {
        None
    }
}

#[test]
fn a_lost_or_closed_session_is_replaced_by_the_usable_one_of_its_connection() {
    let context = Context::new(&Sessions);
    for session in [1, 2, 3] {
        assert_eq!(usable_session(&context, session), Some(1));
    }
    assert_eq!(usable_session(&context, 9), None);
}
