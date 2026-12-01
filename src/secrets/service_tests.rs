//! The keyring on a private bus: a stand-in Secret Service (`Mock`) on a `dbus-daemon` of the
//! test's own. The desktop's real keyring is never reached (`service::connect` refuses the
//! session bus in tests).

use super::service::{self, Keyring};
use super::*;
use crate::test_support::PrivateBus;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const ROOT: &str = "/org/freedesktop/secrets";
const LOGIN: &str = "/org/freedesktop/secrets/collection/login";

type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

struct MockItem {
    label: String,
    attrs: HashMap<String, String>,
    value: Vec<u8>,
}

#[derive(Default)]
struct Shared {
    locked: bool,
    /// What the user answers the unlock prompt.
    accept_unlock: bool,
    unlock_prompts: u32,
    items: std::collections::BTreeMap<u32, MockItem>,
    next: u32,
    prompts: u32,
}

type State = Arc<Mutex<Shared>>;

fn path(p: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(p.to_string()).unwrap()
}

fn locked_error() -> zbus::fdo::Error {
    zbus::fdo::Error::Failed("org.freedesktop.Secret.Error.IsLocked".into())
}

struct Service(State);

#[zbus::interface(name = "org.freedesktop.Secret.Service")]
impl Service {
    fn open_session(&self, algorithm: String, _input: OwnedValue) -> zbus::fdo::Result<(OwnedValue, OwnedObjectPath)> {
        if algorithm != "plain" {
            return Err(zbus::fdo::Error::NotSupported(algorithm));
        }
        Ok((OwnedValue::try_from(Value::from("")).unwrap(), path("/org/freedesktop/secrets/session/1")))
    }

    fn read_alias(&self, name: String) -> OwnedObjectPath {
        path(if name == "default" { LOGIN } else { "/" })
    }

    async fn unlock(
        &self,
        objects: Vec<OwnedObjectPath>,
        #[zbus(object_server)] server: &zbus::ObjectServer,
    ) -> zbus::fdo::Result<(Vec<OwnedObjectPath>, OwnedObjectPath)> {
        let n = {
            let mut s = self.0.lock();
            if !s.locked {
                return Ok((objects, path("/")));
            }
            s.prompts += 1;
            s.prompts
        };
        let p = format!("{ROOT}/prompt/{n}");
        server.at(p.as_str(), Prompt(self.0.clone())).await?;
        Ok((vec![], path(&p)))
    }
}

struct Collection(State);

#[zbus::interface(name = "org.freedesktop.Secret.Collection")]
impl Collection {
    fn search_items(&self, attributes: HashMap<String, String>) -> Vec<OwnedObjectPath> {
        let s = self.0.lock();
        s.items
            .iter()
            .filter(|(_, i)| attributes.iter().all(|(k, v)| i.attrs.get(k) == Some(v)))
            .map(|(n, _)| path(&format!("{LOGIN}/{n}")))
            .collect()
    }

    async fn create_item(
        &self,
        properties: HashMap<String, OwnedValue>,
        secret: Secret,
        replace: bool,
        #[zbus(object_server)] server: &zbus::ObjectServer,
    ) -> zbus::fdo::Result<(OwnedObjectPath, OwnedObjectPath)> {
        let label = properties
            .get("org.freedesktop.Secret.Item.Label")
            .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
            .unwrap_or_default();
        let attrs: HashMap<String, String> = properties
            .get("org.freedesktop.Secret.Item.Attributes")
            .and_then(|v| HashMap::try_from(v.try_clone().ok()?).ok())
            .unwrap_or_default();
        let (n, new) = {
            let mut s = self.0.lock();
            if s.locked {
                return Err(locked_error());
            }
            let same = s.items.iter().find(|(_, i)| i.attrs == attrs).map(|(n, _)| *n).filter(|_| replace);
            let n = same.unwrap_or_else(|| {
                s.next += 1;
                s.next
            });
            s.items.insert(n, MockItem { label, attrs, value: secret.2 });
            (n, same.is_none())
        };
        let p = format!("{LOGIN}/{n}");
        if new {
            server.at(p.as_str(), Item(self.0.clone(), n)).await?;
        }
        Ok((path(&p), path("/")))
    }

    #[zbus(property)]
    fn locked(&self) -> bool {
        self.0.lock().locked
    }
}

struct Item(State, u32);

#[zbus::interface(name = "org.freedesktop.Secret.Item")]
impl Item {
    fn get_secret(&self, session: OwnedObjectPath) -> zbus::fdo::Result<Secret> {
        let s = self.0.lock();
        if s.locked {
            return Err(locked_error());
        }
        let i = s.items.get(&self.1).ok_or_else(|| zbus::fdo::Error::UnknownObject("gone".into()))?;
        Ok((session, vec![], i.value.clone(), "text/plain".into()))
    }

    fn delete(&self) -> OwnedObjectPath {
        self.0.lock().items.remove(&self.1);
        path("/")
    }

    #[zbus(property)]
    fn attributes(&self) -> HashMap<String, String> {
        self.0.lock().items.get(&self.1).map(|i| i.attrs.clone()).unwrap_or_default()
    }
}

struct Prompt(State);

#[zbus::interface(name = "org.freedesktop.Secret.Prompt")]
impl Prompt {
    async fn prompt(
        &self,
        _window_id: String,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        let accept = {
            let mut s = self.0.lock();
            s.unlock_prompts += 1;
            if s.accept_unlock {
                s.locked = false;
            }
            s.accept_unlock
        };
        Self::completed(&emitter, !accept, Value::from(vec![path(LOGIN)])).await?;
        Ok(())
    }

    #[zbus(signal)]
    async fn completed(emitter: &SignalEmitter<'_>, dismissed: bool, result: Value<'_>) -> zbus::Result<()>;
}

/// A private bus with the stand-in keyring on it (None without `dbus-daemon`).
struct Mock {
    bus: PrivateBus,
    state: State,
    _conn: zbus::blocking::Connection,
}

impl Mock {
    fn start(shared: Shared) -> Option<Mock> {
        let Some(bus) = PrivateBus::start() else {
            eprintln!("dbus-daemon not available; skipping");
            return None;
        };
        let state: State = Arc::new(Mutex::new(shared));
        let conn = zbus::blocking::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .name("org.freedesktop.secrets")
            .unwrap()
            .serve_at(ROOT, Service(state.clone()))
            .unwrap()
            .serve_at(LOGIN, Collection(state.clone()))
            .unwrap()
            .build()
            .unwrap();
        // Items stored before this start.
        let existing: Vec<u32> = state.lock().items.keys().copied().collect();
        for n in existing {
            conn.object_server().at(format!("{LOGIN}/{n}"), Item(state.clone(), n)).unwrap();
        }
        Some(Mock { bus, state, _conn: conn })
    }

    fn bus(&self) -> Bus {
        Bus::Address(self.bus.address.clone())
    }

    /// Lodestar's items as name → (label, value).
    fn stored(&self) -> BTreeMap<String, (String, String)> {
        self.state
            .lock()
            .items
            .values()
            .filter(|i| i.attrs.get("application").map(String::as_str) == Some("lodestar"))
            .map(|i| (i.attrs["name"].clone(), (i.label.clone(), String::from_utf8(i.value.clone()).unwrap())))
            .collect()
    }
}

fn item(name: &str, value: &str) -> MockItem {
    MockItem {
        label: label(name),
        attrs: HashMap::from([("application".into(), "lodestar".into()), ("name".into(), name.into())]),
        value: value.as_bytes().to_vec(),
    }
}

fn keeper(mock: &Mock, config_dir: &Path, from_config: BTreeMap<String, String>) -> Keeper {
    Keeper::start(Start {
        bus: Some(mock.bus()),
        config_dir: config_dir.to_path_buf(),
        application: "lodestar".into(),
        from_config,
        wake: Box::new(|| {}),
    })
}

fn next(k: &Keeper) -> Report {
    k.wait(Duration::from_secs(20)).expect("a report from the secrets thread")
}

fn map(v: &[(&str, &str)]) -> BTreeMap<String, String> {
    v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

#[test]
fn the_session_bus_is_never_used_in_tests() {
    assert!(service::connect(&Bus::Session).is_err());
}

#[test]
fn store_read_back_and_delete() {
    let Some(mock) = Mock::start(Shared::default()) else { return };
    let conn = service::connect(&mock.bus()).unwrap().expect("the stand-in keyring is found");
    let k = Keyring::open(conn, "lodestar").unwrap();
    assert!(!k.locked().unwrap() && !k.has_items().unwrap());
    k.put("steam-web-api-key", &label("steam-web-api-key"), "TESTKEY123").unwrap();
    k.put("romm-password", &label("romm-password"), "TESTKEY-pass").unwrap();
    // Storing again replaces the item, never a second copy.
    k.put("steam-web-api-key", &label("steam-web-api-key"), "TESTKEY456").unwrap();
    assert_eq!(k.read_all().unwrap(), map(&[("romm-password", "TESTKEY-pass"), ("steam-web-api-key", "TESTKEY456")]));
    let stored = mock.stored();
    assert_eq!(stored.len(), 2);
    assert_eq!(stored["steam-web-api-key"].0, "Lodestar: Steam Web API key");
    k.delete("romm-password").unwrap();
    assert_eq!(k.read_all().unwrap().keys().collect::<Vec<_>>(), ["steam-web-api-key"]);
    // Another application's items (a test home's) are someone else's.
    let other = Keyring::open(service::connect(&mock.bus()).unwrap().unwrap(), "lodestar-test:/x").unwrap();
    assert!(other.read_all().unwrap().is_empty());
}

#[test]
fn no_keyring_on_the_bus_means_the_private_file() {
    let Some(bus) = PrivateBus::start() else { return };
    assert!(service::connect(&Bus::Address(bus.address.clone())).unwrap().is_none());
    let dir = tempfile::tempdir().unwrap();
    let k = Keeper::start(Start {
        bus: Some(Bus::Address(bus.address.clone())),
        config_dir: dir.path().to_path_buf(),
        application: "lodestar".into(),
        from_config: map(&[("steam-web-api-key", "TESTKEY123")]),
        wake: Box::new(|| {}),
    });
    let r = next(&k);
    let file = dir.path().join("secrets.toml");
    assert_eq!(r.place, Some(Place::File(file.clone())));
    assert_eq!(r.moved, ["steam-web-api-key"]);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn keys_move_from_the_config_and_the_file_into_the_keyring() {
    let Some(mock) = Mock::start(Shared::default()) else { return };
    let dir = tempfile::tempdir().unwrap();
    let f = file::KeysFile::in_dir(dir.path());
    f.put("thegamesdb-key", "TESTKEY-tgdb").unwrap();
    let k = keeper(&mock, dir.path(), map(&[("steam-web-api-key", "TESTKEY123")]));
    let r = next(&k);
    assert_eq!(r.place, Some(Place::Keyring(None)));
    assert_eq!(r.moved, ["steam-web-api-key"]);
    assert!(r.problem.is_none(), "{:?}", r.problem);
    assert_eq!(r.loaded.unwrap(), map(&[("steam-web-api-key", "TESTKEY123"), ("thegamesdb-key", "TESTKEY-tgdb")]));
    assert_eq!(mock.stored().len(), 2);
    assert!(!f.exists(), "the keys file goes once the keyring has its keys");
    // Cleared in Settings: removed from the keyring.
    k.sync(map(&[("thegamesdb-key", "TESTKEY-tgdb")]));
    assert!(next(&k).problem.is_none());
    assert_eq!(mock.stored().keys().collect::<Vec<_>>(), ["thegamesdb-key"]);
}

#[test]
fn a_locked_keyring_is_unlocked_or_lodestar_carries_on_without_it() {
    let mut shared = Shared { locked: true, accept_unlock: false, ..Default::default() };
    shared.next = 1;
    shared.items.insert(1, item("steam-web-api-key", "TESTKEY123"));
    let Some(mock) = Mock::start(shared) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper(&mock, dir.path(), map(&[("romm-token", "TESTKEY-rmm")]));
    // Said at once (the app goes on), then the answer: declined.
    let r = next(&k);
    assert!(r.locked && r.loaded.is_none() && r.problem.is_none());
    let r = next(&k);
    assert!(r.locked && r.loaded.is_none() && r.moved.is_empty());
    assert!(r.problem.unwrap().contains("stayed locked"));
    assert_eq!(mock.state.lock().unlock_prompts, 1);
    // A key changed meanwhile can't be stored: said so, nothing asked again.
    k.sync(map(&[("romm-token", "TESTKEY-new")]));
    let r = next(&k);
    assert!(r.locked && r.problem.unwrap().contains("until Lodestar closes"));
    assert_eq!(mock.state.lock().unlock_prompts, 1);
    // Unlock (Settings) and the user says yes: the keys are read and the waiting one moves.
    mock.state.lock().accept_unlock = true;
    k.unlock();
    let r = next(&k);
    assert!(r.locked, "said while the prompt is up");
    let r = next(&k);
    assert!(!r.locked && r.problem.is_none(), "{:?}", r.problem);
    assert_eq!(r.moved, ["romm-token"]);
    assert_eq!(r.loaded.unwrap(), map(&[("romm-token", "TESTKEY-rmm"), ("steam-web-api-key", "TESTKEY123")]));
}

#[test]
fn a_locked_keyring_without_lodestars_keys_asks_nothing_until_one_is_saved() {
    let Some(mock) = Mock::start(Shared { locked: true, accept_unlock: true, ..Default::default() }) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper(&mock, dir.path(), BTreeMap::new());
    let r = next(&k);
    assert!(r.loaded.unwrap().is_empty() && !r.locked);
    assert_eq!(mock.state.lock().unlock_prompts, 0);
    k.sync(map(&[("steamgriddb-key", "TESTKEY-sgdb")]));
    assert!(next(&k).problem.is_none());
    assert_eq!(mock.state.lock().unlock_prompts, 1);
    assert_eq!(mock.stored()["steamgriddb-key"].1, "TESTKEY-sgdb");
}

/// The whole start as the app does it: an older config.toml with keys, the stand-in keyring.
#[test]
fn starting_with_an_old_config_moves_its_keys_and_rewrites_it_without_them() {
    let Some(mock) = Mock::start(Shared::default()) else { return };
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let file = st.paths.config_file();
    crate::test_support::write_file(&file, super::tests::OLD_CONFIG);
    crate::test_support::write_file(&file.with_extension("toml.bak"), super::tests::OLD_CONFIG);
    st.config = Config::load(&file);
    let wanted = in_config(&st.config);
    st.start_secrets(Some(mock.bus()), false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.config.secrets_in_file.values().is_empty()));
    let stored: BTreeMap<String, String> = mock.stored().into_iter().map(|(n, (_, v))| (n, v)).collect();
    assert_eq!(stored, wanted);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("TESTKEY"), "{text}");
    assert!(text.contains("ra_username = \"player\""), "{text}");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    let bak = std::fs::read_to_string(file.with_extension("toml.bak")).unwrap();
    assert!(!bak.contains("TESTKEY"), "{bak}");
    // Still used in memory, and Settings says where they are.
    assert_eq!(st.config.achievements.steam_web_api_key.as_deref(), Some("TESTKEY123"));
    assert_eq!(st.keys_place_text().0, "Kept in your desktop's keyring");
    // The next start reads them from the keyring.
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.config = Config::load(&file);
    assert!(in_config(&st.config).is_empty());
    st.start_secrets(Some(mock.bus()), false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.config.achievements.steam_web_api_key.is_some()));
    assert_eq!(in_config(&st.config), wanted);
}
