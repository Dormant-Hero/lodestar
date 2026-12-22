//! KDE keeps the icons its programs have loaded (Plasma's panel and app menu too) until it is told
//! they changed: the `iconChanged` signal every KDE program listens for on the session bus, from
//! anyone (`KIconLoader`, the same in KDE Frameworks 5 and 6). Without it Plasma shows an old menu
//! icon until its panel starts again. No other desktop listens, so it is sent only on KDE.

use std::time::Duration;
use zbus::connection::Builder;

const PATH: &str = "/KIconLoader";
const INTERFACE: &str = "org.kde.KIconLoader";
const SIGNAL: &str = "iconChanged";
/// The group of icons that changed (`KIconLoader::Desktop`). KDE looks at every icon again
/// whichever it is.
const GROUP: i32 = 0;

/// The longest all of it may take.
const LIMIT: Duration = Duration::from_secs(2);

/// Tell KDE's running programs that icons changed, on KDE and never from a test home. Takes up to
/// [`LIMIT`], so not for the UI thread; a bus that is missing, refuses or doesn't answer is only
/// logged.
pub(super) fn icons_changed() {
    let desktop = desktop();
    let test_home = std::env::var_os("LODESTAR_HOME").is_some();
    match tell(&desktop, test_home, Builder::session) {
        Ok(true) => log::debug!("menu icon: told KDE"),
        Ok(false) => {}
        Err(e) => log::debug!("menu icon: KDE not told ({e})"),
    }
}

fn desktop() -> String {
    std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()
}

/// Whether Lodestar runs on KDE.
pub(crate) fn here() -> bool {
    is_kde(&desktop())
}

/// Whether the desktop is KDE, by `XDG_CURRENT_DESKTOP` (names with colons between them).
fn is_kde(desktop: &str) -> bool {
    desktop.split(':').any(|d| d.eq_ignore_ascii_case("KDE"))
}

/// Send the signal on `bus` when `desktop` is KDE: whether it was sent. The bus isn't even asked
/// for otherwise.
fn tell(desktop: &str, test_home: bool, bus: impl FnOnce() -> zbus::Result<Builder<'static>>) -> Result<bool, String> {
    if test_home || !is_kde(desktop) {
        return Ok(false);
    }
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let sent = rt.block_on(async {
        tokio::time::timeout(LIMIT, async {
            let conn = bus()?.build().await?;
            conn.emit_signal(None::<zbus::names::BusName<'_>>, PATH, INTERFACE, SIGNAL, &(GROUP,)).await?;
            // An answer to anything sent after it means the bus has passed the signal on, so the
            // connection can go.
            zbus::fdo::DBusProxy::new(&conn).await?.get_id().await?;
            Ok::<(), zbus::Error>(())
        })
        .await
    });
    // Never wait for what is left of a connection that didn't answer.
    rt.shutdown_background();
    match sent {
        Ok(Ok(())) => Ok(true),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("the session bus didn't answer in time".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::PrivateBus;
    use std::time::Instant;

    fn at(address: &str) -> impl FnOnce() -> zbus::Result<Builder<'static>> {
        let address = address.to_string();
        move || Builder::address(address.as_str())
    }

    #[test]
    fn kde_is_known_by_its_name_in_the_list() {
        for yes in ["KDE", "kde", "KDE:plasma", "ubuntu:KDE"] {
            assert!(is_kde(yes), "{yes}");
        }
        for no in ["", "GNOME", "ubuntu:GNOME", "X-Cinnamon", "XFCE", "Hyprland", "gamescope", "NOTKDE"] {
            assert!(!is_kde(no), "{no}");
        }
    }

    /// On KDE exactly the signal its programs listen for; on other desktops, and from a test home,
    /// nothing at all.
    #[test]
    fn only_kde_gets_the_signal() {
        let Some(bus) = PrivateBus::start() else {
            eprintln!("dbus-daemon not available; skipping");
            return;
        };
        let conn = zbus::blocking::connection::Builder::address(bus.address.as_str()).unwrap().build().unwrap();
        let rule =
            zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface(INTERFACE).unwrap().build();
        let mut heard = zbus::blocking::MessageIterator::for_match_rule(rule, &conn, Some(16)).unwrap();
        for desktop in ["", "GNOME", "ubuntu:GNOME", "X-Cinnamon", "XFCE", "Hyprland"] {
            assert_eq!(tell(desktop, false, at(&bus.address)), Ok(false), "{desktop}");
        }
        assert_eq!(tell("KDE", true, at(&bus.address)), Ok(false), "a test home");
        assert_eq!(tell("KDE", false, at(&bus.address)), Ok(true));
        // The end of what was sent.
        conn.emit_signal(None::<zbus::names::BusName<'_>>, PATH, INTERFACE, "Done", &()).unwrap();
        let m = heard.next().unwrap().unwrap();
        let h = m.header();
        assert_eq!(h.member().unwrap().as_str(), "iconChanged", "one signal, and none before it");
        assert_eq!(h.path().unwrap().as_str(), "/KIconLoader");
        assert_eq!(m.body().signature().to_string(), "i");
        assert_eq!(m.body().deserialize::<i32>().unwrap(), 0);
        let end = heard.next().unwrap().unwrap();
        assert_eq!(end.header().member().unwrap().as_str(), "Done", "and none after it");
    }

    /// No bus, or one that takes the connection and never says a word: an answer in good time.
    #[test]
    fn a_missing_or_silent_bus_is_harmless() {
        let dir = tempfile::tempdir().unwrap();
        let gone = format!("unix:path={}", dir.path().join("gone").display());
        assert!(tell("KDE", false, at(&gone)).is_err());
        assert!(tell("KDE", false, || Err(zbus::Error::Unsupported)).is_err());
        let sock = dir.path().join("silent");
        let _silent = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        let t = Instant::now();
        assert!(tell("KDE", false, at(&format!("unix:path={}", sock.display()))).is_err());
        assert!(t.elapsed() < LIMIT * 5, "{:?}", t.elapsed());
    }
}
