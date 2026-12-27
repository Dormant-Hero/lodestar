//! The home network: the one the player said to share on.
//!
//! A laptop also goes to cafés and hotels, so sharing runs only on networks it was switched on
//! for. A network is known by two marks together: its profile on this PC (NetworkManager's) and
//! its router's hardware address. The profile alone isn't enough: a cable's profile often fits any
//! cable. Both can be copied by someone who means to, so this only says when to listen; who may
//! connect is up to the keys (`link`).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

/// The network this PC is on now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    /// NetworkManager's id of the profile (empty without NetworkManager).
    pub profile: String,
    /// The router's hardware address.
    pub gateway: String,
    /// What the player knows it as ("Home Wi-Fi").
    pub name: String,
    pub interface: String,
    /// This PC's own address on it.
    pub address: Ipv4Addr,
    pub mask: Ipv4Addr,
}

impl Network {
    /// `ip` is another device on this very network.
    pub fn has(&self, ip: IpAddr) -> bool {
        let IpAddr::V4(ip) = ip else { return false };
        let net = |a: Ipv4Addr| u32::from(a) & u32::from(self.mask);
        is_local(ip) && net(ip) == net(self.address)
    }

    /// The addresses of this network, as a firewall rule names them ("192.168.1.0/24").
    pub fn range(&self) -> String {
        let net = Ipv4Addr::from(u32::from(self.address) & u32::from(self.mask));
        format!("{net}/{}", u32::from(self.mask).count_ones())
    }
}

/// An address only a network at home (or this computer itself) has.
fn is_local(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_loopback()
}

/// Why there is no network to share on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoNetwork {
    /// This PC isn't on a network with a router.
    Offline,
    /// The router hasn't been heard yet: a moment later it may be.
    NotYet,
    /// The network gives out addresses of the internet, not those of a home.
    Public,
}

/// This run may only talk to this computer: a scripted picture (`--screenshot`), and any test
/// home unless it says otherwise (`LODESTAR_SHARING_NET=1`, for two PCs made up of network
/// namespaces). Beside `art::net::local_only`.
pub fn loopback_only() -> bool {
    let test_home = std::env::var_os("LODESTAR_HOME").is_some();
    let allowed = std::env::var_os("LODESTAR_SHARING_NET").is_some_and(|v| v == "1");
    cfg!(test) || crate::art::net::local_only() || (test_home && !allowed)
}

/// This computer alone, for tests.
pub fn loopback() -> Network {
    Network {
        profile: "this-computer".into(),
        gateway: "none".into(),
        name: "This computer".into(),
        interface: "lo".into(),
        address: Ipv4Addr::LOCALHOST,
        mask: Ipv4Addr::new(255, 0, 0, 0),
    }
}

/// The network this PC is on now, by its default route.
pub fn now() -> Result<Network, NoNetwork> {
    if loopback_only() { Ok(loopback()) } else { look() }
}

/// [`now`], whatever run this is.
pub(super) fn look() -> Result<Network, NoNetwork> {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let (interface, gateway) =
        default_routes(&read("/proc/net/route")).into_iter().find(|(i, _)| is_real(i)).ok_or(NoNetwork::Offline)?;
    let (address, mask) = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| i.name == interface)
        .find_map(|i| match i.addr {
            if_addrs::IfAddr::V4(a) if same_net(a.ip, gateway, a.netmask) => Some((a.ip, a.netmask)),
            _ => None,
        })
        .ok_or(NoNetwork::NotYet)?;
    if !is_local(address) {
        return Err(NoNetwork::Public);
    }
    let Some(hardware) = hardware_address(&read("/proc/net/arp"), gateway, &interface) else {
        ask_for(address, gateway);
        return Err(NoNetwork::NotYet);
    };
    let (profile, name) = profile_of(&interface).unwrap_or_else(|| (String::new(), interface.clone()));
    Ok(Network { profile, gateway: hardware, name, interface, address, mask })
}

fn same_net(a: Ipv4Addr, b: Ipv4Addr, mask: Ipv4Addr) -> bool {
    u32::from(a) & u32::from(mask) == u32::from(b) & u32::from(mask)
}

/// Default routes over a router in `/proc/net/route`, the preferred one first.
fn default_routes(text: &str) -> Vec<(String, Ipv4Addr)> {
    const UP_BY_ROUTER: u32 = 0x3;
    let hex = |s: &str| u32::from_str_radix(s, 16).ok();
    let mut found: Vec<(u32, String, Ipv4Addr)> = text
        .lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let [interface, to, gateway, flags, _, _, metric, mask, ..] = f[..] else { return None };
            let default = hex(to)? == 0 && hex(mask)? == 0 && hex(flags)? & UP_BY_ROUTER == UP_BY_ROUTER;
            // (The address as the machine has it in memory.)
            let gateway = Ipv4Addr::from(hex(gateway)?.to_ne_bytes());
            default.then(|| Some((metric.parse().ok()?, interface.to_string(), gateway)))?
        })
        .collect();
    found.sort_by_key(|(metric, ..)| *metric);
    found.into_iter().map(|(_, i, g)| (i, g)).collect()
}

/// `interface` is a network card, cabled or wireless (or a bridge over one), not a VPN's tunnel.
fn is_real(interface: &str) -> bool {
    const ETHERNET: &str = "1";
    let dir = std::path::Path::new("/sys/class/net").join(interface);
    let kind = std::fs::read_to_string(dir.join("type")).unwrap_or_default();
    // (A tunnel that acts like a card, `tap`, has these flags.)
    kind.trim() == ETHERNET && !dir.join("tun_flags").exists()
}

/// The hardware address of `ip` in `/proc/net/arp`.
fn hardware_address(text: &str, ip: Ipv4Addr, interface: &str) -> Option<String> {
    let ip = ip.to_string();
    text.lines().skip(1).find_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        let [at, _, flags, address, _, on] = f[..] else { return None };
        let known = u32::from_str_radix(flags.trim_start_matches("0x"), 16).ok()? & 0x2 != 0;
        (at == ip && on == interface && known && address != "00:00:00:00:00:00").then(|| address.to_lowercase())
    })
}

/// Make the system find out the router's hardware address: send it an empty message.
fn ask_for(from: Ipv4Addr, gateway: Ipv4Addr) {
    const DISCARD: u16 = 9;
    if let Ok(s) = std::net::UdpSocket::bind((from, 0)) {
        let _ = s.send_to(&[], SocketAddr::from((gateway, DISCARD)));
    }
}

const NM: &str = "org.freedesktop.NetworkManager";

/// The profile NetworkManager has active on `interface`: its id and name.
fn profile_of(interface: &str) -> Option<(String, String)> {
    use zbus::zvariant::OwnedObjectPath;
    let conn =
        zbus::blocking::connection::Builder::system().ok()?.method_timeout(Duration::from_secs(3)).build().ok()?;
    let at = |path: &OwnedObjectPath, kind: &str| {
        zbus::blocking::Proxy::new(&conn, NM, path.clone(), format!("{NM}{kind}")).ok()
    };
    let root = zbus::blocking::Proxy::new(&conn, NM, "/org/freedesktop/NetworkManager", NM).ok()?;
    let active: Vec<OwnedObjectPath> = root.get_property("ActiveConnections").ok()?;
    active.iter().find_map(|path| {
        let c = at(path, ".Connection.Active")?;
        let devices: Vec<OwnedObjectPath> = c.get_property("Devices").ok()?;
        let on = devices.iter().any(|d| {
            at(d, ".Device").and_then(|d| d.get_property::<String>("Interface").ok()).as_deref() == Some(interface)
        });
        (on && !c.get_property::<bool>("Vpn").unwrap_or(false))
            .then(|| Some((c.get_property("Uuid").ok()?, c.get_property("Id").ok()?)))?
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROUTES: &str = "\
Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT
wlo1\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0
enp1\t00000000\t0100A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0
tun0\t00000000\t00000000\t0001\t0\t0\t50\t00000000\t0\t0\t0
virbr0\t007AA8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0
";

    #[test]
    fn the_preferred_default_route_comes_first() {
        let routes = default_routes(ROUTES);
        assert_eq!(
            routes,
            [("enp1".into(), Ipv4Addr::new(192, 168, 0, 1)), ("wlo1".into(), Ipv4Addr::new(192, 168, 1, 1))]
        );
        assert_eq!(default_routes(""), []);
        assert_eq!(default_routes("Iface\nx y z"), []);
    }

    #[test]
    fn the_router_is_known_by_its_hardware_address() {
        let arp = "\
IP address       HW type     Flags       HW address            Mask     Device
192.168.0.1      0x1         0x2         AA:bb:cc:00:11:22     *        enp1
192.168.0.1      0x1         0x2         99:99:99:99:99:99     *        wlo1
192.168.0.7      0x1         0x0         00:00:00:00:00:00     *        enp1
192.168.0.8      0x1         0x2         00:00:00:00:00:00     *        enp1
";
        let of = |last, on| hardware_address(arp, Ipv4Addr::new(192, 168, 0, last), on);
        assert_eq!(of(1, "enp1").as_deref(), Some("aa:bb:cc:00:11:22"));
        assert_eq!((of(7, "enp1"), of(8, "enp1"), of(9, "enp1")), (None, None, None));
    }

    #[test]
    fn only_devices_on_the_same_home_network_belong_to_it() {
        let home =
            Network { address: Ipv4Addr::new(192, 168, 1, 20), mask: Ipv4Addr::new(255, 255, 255, 0), ..loopback() };
        assert_eq!(home.range(), "192.168.1.0/24");
        for (ip, on) in [
            ("192.168.1.7", true),
            ("192.168.2.7", false),
            ("10.0.0.1", false),
            ("8.8.8.8", false),
            ("127.0.0.1", false),
            ("fe80::1", false),
            ("::ffff:192.168.1.7", false),
        ] {
            assert_eq!(home.has(ip.parse().unwrap()), on, "{ip}");
        }
        // One huge "home" of internet addresses is none.
        let wide = Network { address: Ipv4Addr::new(8, 8, 8, 1), mask: Ipv4Addr::new(0, 0, 0, 0), ..loopback() };
        assert!(!wide.has("9.9.9.9".parse().unwrap()));
    }

    /// Tests never see, or listen on, the real network.
    #[test]
    fn a_test_run_is_only_on_this_computer() {
        assert!(loopback_only());
        assert_eq!(now(), Ok(loopback()));
    }
}
