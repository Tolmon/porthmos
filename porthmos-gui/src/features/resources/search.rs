//! One container search over every connected server. Each server is only asked for its container list, the same
//! read the page makes; the text is matched here and never leaves this computer.

use std::collections::HashSet;

use porthmos_feature_resources::{Container, Listing, Refusal};

/// Servers read at the same time.
pub const AT_ONCE: usize = 4;
/// Set on every search request, so its answer is never taken for the page's own listing.
const RUN: u64 = 1 << 63;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Queued,
    Asked(u64),
    Done(Result<Vec<Container>, Refusal>),
}

#[derive(Default)]
pub struct Search {
    pub query: String,
    /// The servers of the latest search; empty when none is shown.
    pub servers: Vec<(String, Answer)>,
    /// Requests the engine still works on, kept when the results are closed so the limit holds.
    in_flight: HashSet<u64>,
    last: u64,
}

impl Search {
    pub fn shown(&self) -> bool {
        !self.servers.is_empty()
    }

    pub fn running(&self) -> bool {
        self.servers.iter().any(|(_, answer)| !matches!(answer, Answer::Done(_)))
    }

    /// Whether pressing Search would do anything.
    pub fn ready(&self) -> bool {
        !self.query.trim().is_empty() && !self.running()
    }

    /// Starts over on the open connections; returns the requests to send now.
    pub fn start(&mut self, open: &[String]) -> Vec<(u64, String)> {
        if !self.ready() {
            return Vec::new();
        }
        self.servers.clear();
        for name in open {
            // Two tabs may show one server.
            if !self.servers.iter().any(|(known, _)| known == name) {
                self.servers.push((name.clone(), Answer::Queued));
            }
        }
        self.fill()
    }

    fn fill(&mut self) -> Vec<(u64, String)> {
        let mut requests = Vec::new();
        for (name, answer) in &mut self.servers {
            if self.in_flight.len() >= AT_ONCE {
                break;
            }
            if *answer == Answer::Queued {
                self.last += 1;
                let run = RUN | self.last;
                *answer = Answer::Asked(run);
                self.in_flight.insert(run);
                requests.push((run, name.clone()));
            }
        }
        requests
    }

    /// Takes the answer to one of its own requests; returns the requests that may now be sent.
    pub fn answered(&mut self, listing: &Listing) -> Vec<(u64, String)> {
        if !self.in_flight.remove(&listing.run) {
            return Vec::new();
        }
        if let Some((_, answer)) = self.servers.iter_mut().find(|(_, answer)| *answer == Answer::Asked(listing.run)) {
            *answer = Answer::Done(listing.result.clone());
        }
        self.fill()
    }

    pub fn close(&mut self) {
        self.query.clear();
        self.servers.clear();
    }

    /// The containers whose name or image holds the text, ignoring case.
    pub fn matches<'a>(&self, containers: &'a [Container]) -> Vec<&'a Container> {
        let wanted = self.query.trim().to_lowercase();
        let holds = |text: &str| text.to_lowercase().contains(&wanted);
        containers.iter().filter(|one| holds(&one.name) || holds(&one.image)).collect()
    }
}
