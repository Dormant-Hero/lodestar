//! What to do about a firewall that keeps the other PC out. Lodestar never changes one: it says
//! which command does, for the home network only.

use super::home::Network;
use std::time::Duration;

/// The firewall programs Lodestar knows a command for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Firewall {
    Ufw,
    /// With the zone the home network is in, when it says.
    Firewalld(Option<String>),
}

/// The firewall running on this PC, as far as an ordinary program can see.
pub fn running(network: &Network) -> Option<Firewall> {
    if ufw_is_on(&std::fs::read_to_string("/etc/ufw/ufw.conf").unwrap_or_default()) {
        return Some(Firewall::Ufw);
    }
    firewalld(&network.interface)
}

fn ufw_is_on(conf: &str) -> bool {
    conf.lines().any(|l| {
        let l = l.trim().to_lowercase();
        l.strip_prefix("enabled").is_some_and(|v| v.trim_start().trim_start_matches('=').trim() == "yes")
    })
}

fn firewalld(interface: &str) -> Option<Firewall> {
    const NAME: &str = "org.fedoraproject.FirewallD1";
    let conn =
        zbus::blocking::connection::Builder::system().ok()?.method_timeout(Duration::from_secs(2)).build().ok()?;
    let bus = zbus::blocking::fdo::DBusProxy::new(&conn).ok()?;
    if !bus.name_has_owner(NAME.try_into().ok()?).ok()? {
        return None;
    }
    let zone = zbus::blocking::Proxy::new(&conn, NAME, "/org/fedoraproject/FirewallD1", format!("{NAME}.zone"))
        .and_then(|p| p.call::<_, _, String>("getZoneOfInterface", &interface))
        .ok()
        .filter(|z| !z.is_empty() && z.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'));
    Some(Firewall::Firewalld(zone))
}

impl Firewall {
    /// The command that lets the PCs of `network` in on `port`, and nobody else.
    pub fn command(&self, network: &Network, port: u16) -> String {
        let range = network.range();
        match self {
            Firewall::Ufw => format!("sudo ufw allow from {range} to any port {port} proto tcp"),
            Firewall::Firewalld(zone) => {
                let zone = zone.as_ref().map(|z| format!(" --zone={z}")).unwrap_or_default();
                let rule = format!(
                    "--add-rich-rule='rule family=\"ipv4\" source address=\"{range}\" port port=\"{port}\" \
                     protocol=\"tcp\" accept'"
                );
                // For now, and from the next start on.
                format!("sudo firewall-cmd{zone} {rule} && sudo firewall-cmd --permanent{zone} {rule}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ufw_is_on_when_its_settings_say_so() {
        assert!(ufw_is_on("# comment\nENABLED=yes\nLOGLEVEL=low\n"));
        assert!(ufw_is_on("enabled = yes"));
        for off in ["", "ENABLED=no\n", "#ENABLED=yes\n", "ENABLED=\n"] {
            assert!(!ufw_is_on(off), "{off}");
        }
    }

    #[test]
    fn a_command_opens_one_port_to_the_home_network_only() {
        let home = Network {
            address: [192, 168, 0, 20].into(),
            mask: [255, 255, 255, 0].into(),
            ..super::super::home::loopback()
        };
        assert_eq!(
            Firewall::Ufw.command(&home, 28757),
            "sudo ufw allow from 192.168.0.0/24 to any port 28757 proto tcp"
        );
        let rule = "--add-rich-rule='rule family=\"ipv4\" source address=\"192.168.0.0/24\" port port=\"28757\" \
                    protocol=\"tcp\" accept'";
        assert_eq!(
            Firewall::Firewalld(Some("home".into())).command(&home, 28757),
            format!("sudo firewall-cmd --zone=home {rule} && sudo firewall-cmd --permanent --zone=home {rule}")
        );
        assert!(Firewall::Firewalld(None).command(&home, 1).starts_with("sudo firewall-cmd --add-rich-rule="));
    }
}
