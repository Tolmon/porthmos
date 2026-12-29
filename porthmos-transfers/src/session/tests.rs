use std::{
    any::{Any, TypeId},
    sync::Mutex,
};

use porthmos_kernel::{Envelope, Location, Message, OpenSession, Outbox, Services, Session, Severity, tasks::Tasks};

use super::*;

/// Session 1 is open, 2 is lost, 3 is closed, all of "srv"; only "srv" has a usable session, 1.
#[derive(Default)]
struct Sessions {
    changed: Mutex<Vec<Location>>,
}

impl Services for Sessions {
    fn report(&self, _: Severity, _: Message) {}
    fn info(&self, _: Message) {}
    fn announce(&self, _: Severity, _: Message) {}
    fn location_changed(&self, location: Location) {
        self.changed.lock().unwrap().push(location);
    }
    fn trail(&self, _: SessionId) -> porthmos_kernel::Trail {
        Box::new(|_, _, _| {})
    }
    fn record_history(&self, _: Box<dyn Any + Send>) {}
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
    fn reserve_session(&self, _: &str) -> SessionId {
        0
    }
    fn capability(&self, _: SessionId, _: TypeId) -> Option<Box<dyn Any + Send>> {
        None
    }
}

#[test]
fn a_lost_or_closed_session_is_replaced_by_the_usable_one_of_its_connection() {
    let sessions = Sessions::default();
    let context = Context::new(&sessions);
    for session in [1, 2, 3] {
        assert_eq!(usable_session(&context, session), Some(1));
    }
    assert_eq!(usable_session(&context, 9), None);
}

#[test]
fn a_closed_server_is_not_listed_again() {
    let sessions = Sessions::default();
    let context = Context::new(&sessions);
    for session in [1, 3] {
        refresh_destination(&context, session, Direction::Upload);
        refresh_source(&context, session, Direction::Download);
    }
    refresh_destination(&context, 3, Direction::Download);
    refresh_source(&context, 3, Direction::Upload);
    let server = Location::Session(1);
    assert_eq!(*sessions.changed.lock().unwrap(), [server, server, Location::Local, Location::Local]);
}
