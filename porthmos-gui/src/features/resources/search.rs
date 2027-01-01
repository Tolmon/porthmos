//! One search over every connected server: Docker containers, listening ports and systemd services. Each server is only
//! asked for the lists the page reads; the text is matched here and never leaves this computer.

use std::collections::HashMap;

use porthmos_feature_resources::{
    Container, Inspected, InventoryRefusal, Listener, Listing, Part, Refusal, Service, ServiceRefusal, Worked,
};

use crate::features::labels::Id;

/// Servers read at the same time.
pub const AT_ONCE: usize = 4;
/// Set on every search request, so its answer is never taken for the page's own listing.
const RUN: u64 = 1 << 63;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub name: String,
    /// The request; `None` while the server waits its turn.
    pub run: Option<u64>,
    /// Each answer arrives on its own.
    pub containers: Option<Result<Vec<Container>, Refusal>>,
    pub ports: Option<Result<Part<Listener>, InventoryRefusal>>,
    pub services: Option<Result<Vec<Service>, ServiceRefusal>>,
}

impl Server {
    pub fn done(&self) -> bool {
        self.containers.is_some() && self.ports.is_some() && self.services.is_some()
    }

    pub fn failed(&self) -> bool {
        matches!(self.containers, Some(Err(_)))
            || matches!(self.ports, Some(Err(_)))
            || matches!(self.services, Some(Err(_)))
    }
}

#[derive(Default)]
struct Pending {
    containers: bool,
    ports: bool,
    services: bool,
}

#[derive(Default)]
pub struct Search {
    pub query: String,
    /// Only the servers of this group or tag are searched; `None` is all of them.
    pub scope: Option<Id>,
    /// The servers of the latest search; empty when none is shown.
    pub servers: Vec<Server>,
    /// Servers the engine still works on, kept when the results are closed so the limit holds.
    in_flight: HashMap<u64, Pending>,
    last: u64,
}

impl Search {
    pub fn shown(&self) -> bool {
        !self.servers.is_empty()
    }

    pub fn running(&self) -> bool {
        self.servers.iter().any(|server| !server.done())
    }

    /// Whether pressing Search would do anything.
    pub fn ready(&self) -> bool {
        !self.query.trim().is_empty() && !self.running()
    }

    /// Starts over on the open connections; returns the servers to ask now, for every list.
    pub fn start(&mut self, open: &[String]) -> Vec<(u64, String)> {
        if !self.ready() {
            return Vec::new();
        }
        self.servers.clear();
        for name in open {
            // Two tabs may show one server.
            if !self.servers.iter().any(|known| &known.name == name) {
                self.servers.push(Server {
                    name: name.clone(),
                    run: None,
                    containers: None,
                    ports: None,
                    services: None,
                });
            }
        }
        self.fill()
    }

    fn fill(&mut self) -> Vec<(u64, String)> {
        let mut requests = Vec::new();
        for server in &mut self.servers {
            if self.in_flight.len() >= AT_ONCE {
                break;
            }
            if server.run.is_none() {
                self.last += 1;
                let run = RUN | self.last;
                server.run = Some(run);
                self.in_flight.insert(run, Pending { containers: true, ports: true, services: true });
                requests.push((run, server.name.clone()));
            }
        }
        requests
    }

    /// Takes the container list of one of its own requests; returns the servers that may now be asked.
    pub fn listed(&mut self, listing: &Listing) -> Vec<(u64, String)> {
        if !self.in_flight.get_mut(&listing.run).is_some_and(|pending| std::mem::take(&mut pending.containers)) {
            return Vec::new();
        }
        if let Some(server) = self.server(listing.run) {
            server.containers = Some(listing.result.clone());
        }
        self.free(listing.run)
    }

    /// The same for the listening ports.
    pub fn inspected(&mut self, inspected: &Inspected) -> Vec<(u64, String)> {
        if !self.in_flight.get_mut(&inspected.run).is_some_and(|pending| std::mem::take(&mut pending.ports)) {
            return Vec::new();
        }
        if let Some(server) = self.server(inspected.run) {
            server.ports = Some(inspected.result.as_ref().map(|found| found.ports.clone()).map_err(|&why| why));
        }
        self.free(inspected.run)
    }

    /// And for the services, which come with the server's Node apps; those are not searched.
    pub fn worked(&mut self, worked: &Worked) -> Vec<(u64, String)> {
        if !self.in_flight.get_mut(&worked.run).is_some_and(|pending| std::mem::take(&mut pending.services)) {
            return Vec::new();
        }
        if let Some(server) = self.server(worked.run) {
            let found = worked.found.as_ref().map(|found| found.services.clone());
            // Nothing at all means the server could not be asked.
            server.services = Some(found.unwrap_or(Err(ServiceRefusal::Unreadable)));
        }
        self.free(worked.run)
    }

    fn server(&mut self, run: u64) -> Option<&mut Server> {
        self.servers.iter_mut().find(|server| server.run == Some(run))
    }

    /// A place is free once every answer of a server is in.
    fn free(&mut self, run: u64) -> Vec<(u64, String)> {
        if self.in_flight.get(&run).is_some_and(|pending| !pending.containers && !pending.ports && !pending.services) {
            self.in_flight.remove(&run);
        }
        self.fill()
    }

    pub fn close(&mut self) {
        self.query.clear();
        self.servers.clear();
    }

    fn wanted(&self) -> String {
        self.query.trim().to_lowercase()
    }

    /// The containers whose name or image holds the text, ignoring case.
    pub fn matches<'a>(&self, containers: &'a [Container]) -> Vec<&'a Container> {
        let wanted = self.wanted();
        let holds = |text: &str| text.to_lowercase().contains(&wanted);
        containers.iter().filter(|one| holds(&one.name) || holds(&one.image)).collect()
    }

    /// The services whose name holds the text, ignoring case.
    pub fn services<'a>(&self, services: &'a [Service]) -> Vec<&'a Service> {
        let wanted = self.wanted();
        services.iter().filter(|one| one.name.to_lowercase().contains(&wanted)).collect()
    }

    /// The sockets on exactly that port number, or whose program name holds the text, ignoring case.
    pub fn listeners<'a>(&self, ports: &'a [Listener]) -> Vec<&'a Listener> {
        let wanted = self.wanted();
        let number = wanted.parse::<u16>().ok();
        let holds = |one: &Listener| one.program.as_ref().is_some_and(|name| name.to_lowercase().contains(&wanted));
        ports.iter().filter(|one| Some(one.port) == number || holds(one)).collect()
    }

    /// Whether a program could have been missed because the account may not see its name.
    pub fn hidden_programs(&self, ports: &[Listener]) -> bool {
        self.wanted().parse::<u16>().is_err() && ports.iter().any(|one| one.program.is_none())
    }
}
