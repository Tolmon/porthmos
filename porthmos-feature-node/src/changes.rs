//! What a server's Node holds and did: the routes of its desired state (`control`) and what it has announced since
//! it started (`events`). Read only, and both are messages a Node already answers.

use porthmos_api::{EVENTS_CAPABILITY, MAX_EVENTS_PER_BATCH, Message, control, decode};
use porthmos_exec::Exec;
use serde::Deserialize;

use crate::apps::{Apps, account, answer};
use crate::probe::Node;

/// The most pages asked for; what is past them is said to be left out.
const MAX_PAGES: usize = 16;

/// A route of the desired state. Every text is the server's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldRoute {
    /// The desired item that holds it, which GitOps names `<project>/<environment>`.
    pub item: String,
    /// The public host name.
    pub host: String,
    pub app: String,
    pub port: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Routes {
    pub routes: Vec<HeldRoute>,
    /// Nothing was left out, so a route that is not here is not held.
    pub complete: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Announced {
    /// Oldest first.
    pub events: Vec<porthmos_api::Event>,
    pub complete: bool,
}

#[derive(Deserialize)]
struct Target {
    app: String,
    port: u16,
}

/// Adds the routes of one desired item; `false` when one could not be read.
fn add(found: &mut Vec<HeldRoute>, item: &control::Item) -> bool {
    let Some(routes) = item.body.get("routes").filter(|_| item.kind == control::ItemKind::Desired) else {
        return true;
    };
    let Some(routes) = routes.as_object() else {
        return false;
    };
    let mut whole = true;
    for (host, target) in routes {
        match Target::deserialize(target) {
            Ok(Target { app, port }) => {
                found.push(HeldRoute { item: item.name.clone(), host: host.clone(), app, port });
            }
            Err(_) => whole = false,
        }
    }
    whole
}

/// The `Err` is why there is nothing, never `Apps::Read`.
pub async fn routes(exec: &dyn Exec) -> Result<Routes, Apps> {
    ask_routes(exec).await.unwrap_or(Err(Apps::Node(Node::Unreachable)))
}

async fn ask_routes(exec: &dyn Exec) -> Option<Result<Routes, Apps>> {
    let subject = match account(exec).await? {
        Ok(subject) => subject,
        Err(failed) => return Some(Err(failed)),
    };
    let (mut found, mut after, mut first, mut whole) = (Vec::new(), None, None, true);
    for _ in 0..MAX_PAGES {
        let question = control::encode(&control::Message::Control { subject: subject.clone(), after }).ok()?;
        let line = match answer(exec, control::CAPABILITY, question).await? {
            Ok(line) => line,
            Err(failed) => return Some(Err(failed)),
        };
        let Ok(control::Message::ControlPage { revision, items, next }) = control::decode(&line) else {
            return Some(Err(Apps::NoAnswer));
        };
        // Pages of two revisions are not one list.
        whole &= *first.get_or_insert(revision) == revision;
        for item in &items {
            whole &= add(&mut found, item);
        }
        if next.is_none() {
            return Some(Ok(Routes { routes: found, complete: whole }));
        }
        after = next;
    }
    Some(Ok(Routes { routes: found, complete: false }))
}

/// As [`routes`]. A Node with nothing to tell answers after a few seconds.
pub async fn events(exec: &dyn Exec) -> Result<Announced, Apps> {
    ask_events(exec).await.unwrap_or(Err(Apps::Node(Node::Unreachable)))
}

async fn ask_events(exec: &dyn Exec) -> Option<Result<Announced, Apps>> {
    let subject = match account(exec).await? {
        Ok(subject) => subject,
        Err(failed) => return Some(Err(failed)),
    };
    let (mut events, mut boot, mut after) = (Vec::new(), None, None);
    for _ in 0..MAX_PAGES {
        let question = Message::Events { subject: subject.clone(), boot, after };
        let line = match answer(exec, EVENTS_CAPABILITY, porthmos_api::encode(&question).ok()?).await? {
            Ok(line) => line,
            Err(failed) => return Some(Err(failed)),
        };
        let Ok(Message::EventBatch { boot: now, next, lost, events: batch }) = decode(&line) else {
            return Some(Err(Apps::NoAnswer));
        };
        // Asking again after a short batch would only wait for something new.
        let last = batch.len() < MAX_EVENTS_PER_BATCH;
        events.extend(batch);
        if last || lost {
            return Some(Ok(Announced { events, complete: !lost }));
        }
        (boot, after) = (Some(now), Some(next));
    }
    Some(Ok(Announced { events, complete: false }))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn item(kind: control::ItemKind, body: Value) -> control::Item {
        let body = body.as_object().expect("an object").clone();
        control::Item { kind, name: "shop/prod".into(), revision: 1, body }
    }

    #[test]
    fn only_readable_routes_of_desired_items_are_taken() {
        let mut found = Vec::new();
        let body = json!({ "routes": { "a.example": { "app": "web", "port": 80, "tls": "auto" } } });
        assert!(add(&mut found, &item(control::ItemKind::Desired, body.clone())));
        assert!(add(&mut found, &item(control::ItemKind::Server, body)));
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].app.as_str(), found[0].port), ("web", 80));
        let bad = json!({ "routes": { "b.example": { "app": "web" } } });
        assert!(!add(&mut found, &item(control::ItemKind::Desired, bad)));
        assert_eq!(found.len(), 1);
    }
}
