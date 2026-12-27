//! Finding the other PCs on the home network, and being found: multicast DNS
//! (`_lodestar._tcp.local`), as printers and TVs do it.
//!
//! What is announced is a random name (new for every network) and the port. The PC's own name is
//! announced only while the player pairs a PC, so that the other one can show it in a list.
//! Nothing here says who a PC is: that takes a connection (`link`).

use super::home::Network;
use mdns_sd::{IfKind, IfPredicate, Receiver, ServiceDaemon, ServiceEvent, ServiceInfo};
use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};

const SERVICE: &str = "_lodestar._tcp.local.";
/// What the name of a PC that pairs is announced under.
const NAME: &str = "name";
/// The most PCs kept: a stranger can announce any number.
const MOST: usize = 32;

/// Another Lodestar on this network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// What it is announced as: says that two sightings are the same PC, nothing more.
    pub announced: String,
    pub at: SocketAddr,
    /// The player pairs a PC there now: what it calls itself (nothing proves it).
    pub pairing: Option<String>,
}

pub struct Finder {
    daemon: ServiceDaemon,
    events: Receiver<ServiceEvent>,
    network: Network,
    announced: String,
    port: u16,
    found: BTreeMap<String, Found>,
    /// This PC's own announced name came from another address.
    copy: bool,
}

impl Finder {
    /// Look for others on `network` and tell them of this one, which answers on `port`.
    pub fn start(network: &Network, announced: &str, port: u16) -> Result<Finder, String> {
        Finder::start_on(network, announced, port, mdns_sd::MDNS_PORT)
    }

    fn start_on(network: &Network, announced: &str, port: u16, mdns_port: u16) -> Result<Finder, String> {
        let daemon = ServiceDaemon::new_with_port(mdns_port).map_err(|e| e.to_string())?;
        let events = Finder::set_up(&daemon, network).map_err(|e| {
            let _ = daemon.shutdown();
            e.to_string()
        })?;
        let (network, announced) = (network.clone(), announced.to_string());
        let f = Finder { daemon, events, network, announced, port, found: BTreeMap::new(), copy: false };
        f.announce(None)?;
        Ok(f)
    }

    /// Only the home network: no VPN, no container, no virtual machine hears of it.
    fn set_up(daemon: &ServiceDaemon, network: &Network) -> mdns_sd::Result<Receiver<ServiceEvent>> {
        daemon.disable_interface(IfKind::All)?;
        let (interface, own) = (network.interface.clone(), IpAddr::V4(network.address));
        daemon.enable_interface(IfKind::Predicate(IfPredicate::new(move |i| i.name == interface && i.ip() == own)))?;
        daemon.browse(SERVICE)
    }

    /// Tell the others of this PC, with its name while the player pairs one.
    pub fn announce(&self, pairing: Option<&str>) -> Result<(), String> {
        let host = format!("{}.local.", self.announced);
        // Every announcement is unlike all before: one that says again what was said a while ago
        // is taken for old news, and the name of a PC that no longer pairs would stay.
        let news = new_announced_name()?;
        let said: Vec<(&str, &str)> = [("n", news.as_str())].into_iter().chain(pairing.map(|n| (NAME, n))).collect();
        ServiceInfo::new(SERVICE, &self.announced, &host, IpAddr::V4(self.network.address), self.port, &said[..])
            .and_then(|info| self.daemon.register(info))
            .map_err(|e| e.to_string())
    }

    /// The PCs there now. True: something changed since last asked.
    pub fn look(&mut self) -> bool {
        let before = self.found.clone();
        while let Ok(event) = self.events.try_recv() {
            match event {
                ServiceEvent::ServiceResolved(s) => {
                    let announced = s.fullname.strip_suffix(SERVICE).unwrap_or_default().trim_end_matches('.');
                    // The nearest thing to an identity: random letters, as Lodestar makes them.
                    if !is_announced_name(announced) {
                        continue;
                    }
                    let at = s.get_addresses_v4().into_iter().filter(|a| *a != self.network.address);
                    let at = at.filter(|a| self.network.has(IpAddr::V4(*a))).min();
                    if announced == self.announced {
                        self.copy |= at.is_some();
                        continue;
                    }
                    match at {
                        Some(a) if self.found.len() < MOST || self.found.contains_key(&s.fullname) => {
                            let pairing = s.txt_properties.get_property_val_str(NAME).and_then(super::pair::clean_name);
                            let found =
                                Found { announced: announced.to_string(), at: SocketAddr::from((a, s.port)), pairing };
                            self.found.insert(s.fullname.clone(), found);
                        }
                        Some(_) => {}
                        None => {
                            self.found.remove(&s.fullname);
                        }
                    }
                }
                ServiceEvent::ServiceRemoved(_, name) => {
                    self.found.remove(&name);
                }
                _ => {}
            }
        }
        self.found != before
    }

    /// It hears nothing any more.
    pub fn is_over(&self) -> bool {
        self.events.is_disconnected()
    }

    /// Another PC is announced under this one's own name: its Lodestar's data may be a copy of
    /// this one's.
    pub fn copy_seen(&self) -> bool {
        self.copy
    }

    pub fn found(&self) -> impl Iterator<Item = &Found> {
        self.found.values()
    }
}

impl Drop for Finder {
    /// Says goodbye to the others (the daemon does, for what it announced) and stops.
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

/// A new name to be announced under.
pub fn new_announced_name() -> Result<String, String> {
    let random = ring::rand::generate::<[u8; 10]>(&ring::rand::SystemRandom::new());
    Ok(super::identity::hex(&random.map_err(|_| "the system gave no random numbers")?.expose()))
}

fn is_announced_name(name: &str) -> bool {
    name.len() == 20 && super::identity::from_hex(name).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn an_announced_name_is_random_and_says_nothing() {
        let (a, b) = (new_announced_name().unwrap(), new_announced_name().unwrap());
        assert!(a != b && is_announced_name(&a));
        for other in ["", "Marks-PC", "00", "zz000000000000000000"] {
            assert!(!is_announced_name(other), "{other}");
        }
    }

    /// Two PCs find each other, hear a name only while pairing, and miss one that left.
    /// Not among the others: joining a multicast group shows on every network of this computer.
    /// `unshare -Urn sh -c 'ip link set lo up multicast on; ip addr add 127.0.0.2/8 dev lo; <the tests> --ignored a_pc_finds'`
    #[test]
    #[ignore = "needs a network of its own"]
    fn a_pc_finds_the_other_ones() {
        let routes = std::fs::read_to_string("/proc/net/route").unwrap();
        assert!(routes.lines().count() < 2, "this is a real network");
        let on = |last: u8| Network { address: [127, 0, 0, last].into(), ..super::super::home::loopback() };
        let names = [new_announced_name().unwrap(), new_announced_name().unwrap()];
        let start = |last, name: &str| Finder::start_on(&on(last), name, 1000 + u16::from(last), 15353).unwrap();
        let (mut a, b) = (start(1, &names[0]), start(2, &names[1]));
        let mut sees = |what: &dyn Fn(&[&Found]) -> bool| {
            let until = Instant::now() + Duration::from_secs(10);
            while Instant::now() < until {
                a.look();
                if what(&a.found().collect::<Vec<_>>()) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            false
        };
        let at = SocketAddr::from(([127, 0, 0, 2], 1002));
        assert!(sees(&|f| matches!(f, [f] if f.announced == names[1] && f.at == at && f.pairing.is_none())));
        b.announce(Some("Lap\u{202e}top")).unwrap();
        assert!(sees(&|f| matches!(f, [f] if f.pairing.as_deref() == Some("Laptop"))));
        b.announce(None).unwrap();
        assert!(sees(&|f| matches!(f, [f] if f.pairing.is_none())));
        drop(b);
        assert!(sees(&|f| f.is_empty()));
    }
}
