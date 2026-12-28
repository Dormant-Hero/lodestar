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
use std::time::{Duration, Instant};
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const ROOT: &str = "/org/freedesktop/secrets";
const LOGIN: &str = "/org/freedesktop/secrets/collection/login";
/// A collection that was the default before the user picked another.
const OLD: &str = "/org/freedesktop/secrets/collection/old";

type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

struct MockItem {
    /// The collection it is in.
    collection: &'static str,
    label: String,
    attrs: HashMap<String, String>,
    value: Vec<u8>,
    /// When it was stored (the keyring's clock).
    modified: u64,
}

#[derive(Default)]
struct Shared {
    /// The default collection is locked …
    locked: bool,
    /// … and the old one.
    old_locked: bool,
    /// What the user answers the unlock prompt.
    accept_unlock: bool,
    unlock_prompts: u32,
    items: std::collections::BTreeMap<u32, MockItem>,
    next: u32,
    prompts: u32,
    /// CreateItem fails.
    create_fails: bool,
    /// GetSecret gives back another value than was stored.
    readback_wrong: bool,
    /// GetSecret never answers.
    hang_secrets: bool,
    /// There is no default collection until the user sets one up.
    no_default: bool,
    /// What the user answers when asked to set up a keyring.
    accept_create: bool,
    create_prompts: u32,
    /// Prompts are never answered (the user is still looking at them) …
    hang_prompts: bool,
    /// … and this hears when one is shown.
    shown: Option<crossbeam_channel::Sender<()>>,
    /// Searching finds nothing while locked (as a closed KDE Wallet may).
    hide_when_locked: bool,
    /// Opening a session never answers.
    hang_sessions: bool,
    /// Sessions asked for and left hanging (`hang_sessions`).
    hung: u32,
    /// It has its name but can't open a session yet (still starting) …
    not_ready: bool,
    /// … and how often it said so, and what it says besides.
    refused: u32,
    refusal: &'static str,
    /// CreateItem makes a new item even when asked to replace one.
    never_replace: bool,
    /// The keyring's clock for `Modified`.
    clock: u64,
    /// Sessions opened (each look at the keyring opens one).
    sessions: u32,
    /// Items deleted.
    deletes: u32,
}

impl Shared {
    fn locked_at(&self, collection: &str) -> bool {
        if collection == OLD { self.old_locked } else { self.locked }
    }
}

/// The collection that object `p` (a collection or an item) is in.
fn collection_of(p: &str) -> Option<&'static str> {
    [LOGIN, OLD].into_iter().find(|c| p == *c || p.strip_prefix(c).is_some_and(|rest| rest.starts_with('/')))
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
    async fn open_session(
        &self,
        algorithm: String,
        _input: OwnedValue,
    ) -> zbus::fdo::Result<(OwnedValue, OwnedObjectPath)> {
        let hang = {
            let mut s = self.0.lock();
            s.hung += u32::from(s.hang_sessions);
            s.hang_sessions
        };
        if hang {
            std::future::pending::<()>().await;
        }
        {
            let mut s = self.0.lock();
            if s.not_ready {
                s.refused += 1;
                return Err(zbus::fdo::Error::Failed(format!("not ready yet{}", s.refusal)));
            }
        }
        if algorithm != "plain" {
            return Err(zbus::fdo::Error::NotSupported(algorithm));
        }
        self.0.lock().sessions += 1;
        Ok((OwnedValue::try_from(Value::from("")).unwrap(), path("/org/freedesktop/secrets/session/1")))
    }

    fn read_alias(&self, name: String) -> OwnedObjectPath {
        path(if name == "default" && !self.0.lock().no_default { LOGIN } else { "/" })
    }

    async fn create_collection(
        &self,
        _properties: HashMap<String, OwnedValue>,
        _alias: String,
        #[zbus(object_server)] server: &zbus::ObjectServer,
    ) -> zbus::fdo::Result<(OwnedObjectPath, OwnedObjectPath)> {
        let n = {
            let mut s = self.0.lock();
            s.prompts += 1;
            s.prompts
        };
        let p = format!("{ROOT}/prompt/{n}");
        server.at(p.as_str(), Prompt(self.0.clone(), Asks::SetUp)).await?;
        Ok((path("/"), path(&p)))
    }

    async fn unlock(
        &self,
        objects: Vec<OwnedObjectPath>,
        #[zbus(object_server)] server: &zbus::ObjectServer,
    ) -> zbus::fdo::Result<(Vec<OwnedObjectPath>, OwnedObjectPath)> {
        let (n, wanted) = {
            let mut s = self.0.lock();
            let mut wanted: Vec<&'static str> = objects.iter().filter_map(|o| collection_of(o.as_str())).collect();
            wanted.retain(|c| s.locked_at(c));
            wanted.dedup();
            if wanted.is_empty() {
                return Ok((objects, path("/")));
            }
            s.prompts += 1;
            (s.prompts, wanted)
        };
        let p = format!("{ROOT}/prompt/{n}");
        server.at(p.as_str(), Prompt(self.0.clone(), Asks::Unlock(wanted))).await?;
        Ok((vec![], path(&p)))
    }

    /// Every collection's items, as (unlocked, locked).
    fn search_items(&self, attributes: HashMap<String, String>) -> (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) {
        let s = self.0.lock();
        let (mut open, mut locked) = (vec![], vec![]);
        for (n, i) in s.items.iter().filter(|(_, i)| attributes.iter().all(|(k, v)| i.attrs.get(k) == Some(v))) {
            let found = path(&format!("{}/{n}", i.collection));
            match (s.locked_at(i.collection), s.hide_when_locked) {
                (false, _) => open.push(found),
                (true, false) => locked.push(found),
                (true, true) => {}
            }
        }
        (open, locked)
    }
}

struct Collection(State);

#[zbus::interface(name = "org.freedesktop.Secret.Collection")]
impl Collection {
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
            if s.create_fails {
                return Err(zbus::fdo::Error::Failed("no".into()));
            }
            let replace = replace && !s.never_replace;
            // Replacing looks in this collection only.
            let same = s
                .items
                .iter()
                .find(|(_, i)| i.collection == LOGIN && i.attrs == attrs)
                .map(|(n, _)| *n)
                .filter(|_| replace);
            let n = same.unwrap_or_else(|| {
                s.next += 1;
                s.next
            });
            s.clock += 1;
            let modified = s.clock;
            s.items.insert(n, MockItem { collection: LOGIN, label, attrs, value: secret.2, modified });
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

    #[zbus(property)]
    fn items(&self) -> Vec<OwnedObjectPath> {
        let s = self.0.lock();
        s.items.iter().filter(|(_, i)| i.collection == LOGIN).map(|(n, _)| path(&format!("{LOGIN}/{n}"))).collect()
    }
}

struct Item(State, u32);

#[zbus::interface(name = "org.freedesktop.Secret.Item")]
impl Item {
    async fn get_secret(&self, session: OwnedObjectPath) -> zbus::fdo::Result<Secret> {
        let hang = self.0.lock().hang_secrets;
        if hang {
            std::future::pending::<()>().await;
        }
        let s = self.0.lock();
        let i = s.items.get(&self.1).ok_or_else(|| zbus::fdo::Error::UnknownObject("gone".into()))?;
        if s.locked_at(i.collection) {
            return Err(locked_error());
        }
        let value = if s.readback_wrong { b"OTHER".to_vec() } else { i.value.clone() };
        Ok((session, vec![], value, "text/plain".into()))
    }

    fn delete(&self) -> zbus::fdo::Result<OwnedObjectPath> {
        let mut s = self.0.lock();
        if s.items.get(&self.1).is_some_and(|i| s.locked_at(i.collection)) {
            return Err(locked_error());
        }
        s.items.remove(&self.1);
        s.deletes += 1;
        Ok(path("/"))
    }

    #[zbus(property)]
    fn attributes(&self) -> HashMap<String, String> {
        self.0.lock().items.get(&self.1).map(|i| i.attrs.clone()).unwrap_or_default()
    }

    #[zbus(property)]
    fn modified(&self) -> u64 {
        self.0.lock().items.get(&self.1).map_or(0, |i| i.modified)
    }
}

/// What a prompt asks the user.
enum Asks {
    /// To unlock these collections.
    Unlock(Vec<&'static str>),
    SetUp,
}

struct Prompt(State, Asks);

#[zbus::interface(name = "org.freedesktop.Secret.Prompt")]
impl Prompt {
    async fn prompt(
        &self,
        _window_id: String,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        let (accept, result) = {
            let mut s = self.0.lock();
            if s.hang_prompts {
                if let Some(shown) = &s.shown {
                    let _ = shown.send(());
                }
                return Ok(());
            }
            match &self.1 {
                Asks::Unlock(collections) => {
                    s.unlock_prompts += 1;
                    if s.accept_unlock {
                        for c in collections {
                            if *c == OLD {
                                s.old_locked = false;
                            } else {
                                s.locked = false;
                            }
                        }
                    }
                    (s.accept_unlock, Value::from(collections.iter().map(|c| path(c)).collect::<Vec<_>>()))
                }
                Asks::SetUp => {
                    s.create_prompts += 1;
                    if s.accept_create {
                        s.no_default = false;
                    }
                    (s.accept_create, Value::ObjectPath(LOGIN.try_into().unwrap()))
                }
            }
        };
        Self::completed(&emitter, !accept, result).await?;
        Ok(())
    }

    #[zbus(signal)]
    async fn completed(emitter: &SignalEmitter<'_>, dismissed: bool, result: Value<'_>) -> zbus::Result<()>;
}

/// A private bus with the stand-in keyring on it (None without `dbus-daemon`).
struct Mock {
    bus: PrivateBus,
    state: State,
    conn: zbus::blocking::Connection,
}

impl Mock {
    fn start(shared: Shared) -> Option<Mock> {
        let Some(bus) = PrivateBus::start() else {
            eprintln!("dbus-daemon not available; skipping");
            return None;
        };
        Some(Mock::serve(bus, shared))
    }

    /// The stand-in keyring coming up on `bus`, which may have been there without one.
    fn serve(bus: PrivateBus, shared: Shared) -> Mock {
        let state: State = Arc::new(Mutex::new(shared));
        let conn = zbus::blocking::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .serve_at(ROOT, Service(state.clone()))
            .unwrap()
            .serve_at(LOGIN, Collection(state.clone()))
            .unwrap()
            .build()
            .unwrap();
        // Items stored before this start.
        let existing: Vec<(u32, &str)> = state.lock().items.iter().map(|(n, i)| (*n, i.collection)).collect();
        for (n, collection) in existing {
            conn.object_server().at(format!("{collection}/{n}"), Item(state.clone(), n)).unwrap();
        }
        // Named last, as a keyring that comes up is whole once it has its name.
        conn.request_name("org.freedesktop.secrets").unwrap();
        Mock { bus, state, conn }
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
    item_in(LOGIN, name, value)
}

fn item_in(collection: &'static str, name: &str, value: &str) -> MockItem {
    MockItem {
        collection,
        label: label(name),
        attrs: HashMap::from([("application".into(), "lodestar".into()), ("name".into(), name.into())]),
        value: value.as_bytes().to_vec(),
        modified: 0,
    }
}

fn keeper(mock: &Mock, config_dir: &Path, from_config: BTreeMap<String, String>) -> Keeper {
    Keeper::start(Start {
        bus: Some(mock.bus()),
        config_dir: config_dir.to_path_buf(),
        application: "lodestar".into(),
        from_config,
        recorded: Default::default(),
        cleared: Default::default(),
        dismissed: Default::default(),
        watch_for: Duration::ZERO,
        own_file: false,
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
    let put = |name: &str, v: &str| assert_eq!(k.put(name, &label(name), v).unwrap(), service::Answer::Done);
    put("steam-web-api-key", "TESTKEY123");
    put("romm-password", "TESTKEY-pass");
    // Storing again replaces the item, never a second copy.
    put("steam-web-api-key", "TESTKEY456");
    assert_eq!(k.read_all().unwrap(), map(&[("romm-password", "TESTKEY-pass"), ("steam-web-api-key", "TESTKEY456")]));
    let stored = mock.stored();
    assert_eq!(stored.len(), 2);
    assert_eq!(stored["steam-web-api-key"].0, "Lodestar: Steam Web API key");
    assert_eq!(k.delete("romm-password").unwrap(), service::Removed::All);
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
        recorded: Default::default(),
        cleared: Default::default(),
        dismissed: Default::default(),
        watch_for: Duration::ZERO,
        own_file: false,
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
    assert!(r.loaded && r.problems.is_empty(), "{r:?}");
    assert_eq!(r.holds.unwrap(), map(&[("steam-web-api-key", "TESTKEY123"), ("thegamesdb-key", "TESTKEY-tgdb")]));
    assert_eq!(mock.stored().len(), 2);
    assert!(!f.exists(), "the keys file goes once the keyring has its keys");
    // Cleared in Settings: removed from the keyring.
    k.sync(map(&[("thegamesdb-key", "TESTKEY-tgdb")]));
    assert!(next(&k).problems.is_empty());
    assert_eq!(mock.stored().keys().collect::<Vec<_>>(), ["thegamesdb-key"]);
}

#[test]
fn a_locked_keyring_is_unlocked_or_keys_wait_in_the_private_file() {
    let mut shared = Shared { locked: true, accept_unlock: false, ..Default::default() };
    shared.next = 1;
    shared.items.insert(1, item("steam-web-api-key", "TESTKEY123"));
    let Some(mock) = Mock::start(shared) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper(&mock, dir.path(), map(&[("romm-token", "TESTKEY-rmm")]));
    // Said at once (the app goes on), then the answer: declined.
    let r = next(&k);
    assert!(r.waiting && !r.loaded);
    let r = next(&k);
    let keys = file::KeysFile::in_dir(dir.path());
    assert_eq!(r.place, Some(Place::FileForNow { path: keys.path.clone(), why: Fallback::Locked }));
    assert!(r.loaded && r.problems.is_empty() && r.notice.is_none(), "{r:?}");
    // config.toml's key has a place all the same: the private file, until the keyring opens.
    assert_eq!(r.moved, ["romm-token"]);
    assert_eq!(r.holds.unwrap(), map(&[("romm-token", "TESTKEY-rmm")]));
    assert_eq!(mock.state.lock().unlock_prompts, 1);
    // A key changed meanwhile goes there too, without asking again.
    k.sync(map(&[("romm-token", "TESTKEY-new")]));
    assert!(next(&k).problems.is_empty());
    assert_eq!(mock.state.lock().unlock_prompts, 1);
    assert_eq!(keys.read_all().unwrap(), map(&[("romm-token", "TESTKEY-new")]));
    // Unlock (Settings) and the user says yes: the keyring is read and the file's keys move in.
    mock.state.lock().accept_unlock = true;
    k.use_keyring();
    assert!(next(&k).waiting, "said while the prompt is up");
    let r = next(&k);
    assert_eq!(r.place, Some(Place::Keyring(None)));
    assert!(r.loaded && r.problems.is_empty(), "{r:?}");
    assert_eq!(r.holds.unwrap(), map(&[("romm-token", "TESTKEY-new"), ("steam-web-api-key", "TESTKEY123")]));
    assert_eq!(mock.stored()["romm-token"].1, "TESTKEY-new");
    assert!(!keys.exists(), "the file goes once the keyring has its keys");
}

#[test]
fn a_locked_keyring_without_lodestars_keys_asks_nothing_until_one_is_saved() {
    let Some(mock) = Mock::start(Shared { locked: true, accept_unlock: true, ..Default::default() }) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper(&mock, dir.path(), BTreeMap::new());
    let r = next(&k);
    assert!(r.loaded && r.holds.unwrap().is_empty() && !r.waiting);
    assert_eq!(r.place, Some(Place::Keyring(None)));
    assert_eq!(mock.state.lock().unlock_prompts, 0);
    k.sync(map(&[("steamgriddb-key", "TESTKEY-sgdb")]));
    assert!(next(&k).waiting, "saving a key asks");
    assert!(next(&k).problems.is_empty());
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
    st.config = Config::load_file(&file);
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
    st.config = Config::load_file(&file);
    assert!(in_config(&st.config).is_empty());
    st.start_secrets(Some(mock.bus()), false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.config.achievements.steam_web_api_key.is_some()));
    assert_eq!(in_config(&st.config), wanted);
}

/// A keyring that refuses a key, or gives back another value than it was given: the key goes to
/// the private file instead (never nowhere), and the keyring is set aside for the run.
#[test]
fn a_keyring_that_refuses_or_changes_a_key_leaves_it_in_the_private_file() {
    for shared in
        [Shared { create_fails: true, ..Default::default() }, Shared { readback_wrong: true, ..Default::default() }]
    {
        let Some(mock) = Mock::start(shared) else { return };
        let dir = tempfile::tempdir().unwrap();
        let k = keeper(&mock, dir.path(), map(&[("steam-web-api-key", "TESTKEY123")]));
        let r = next(&k);
        let keys = file::KeysFile::in_dir(dir.path());
        assert_eq!(r.place, Some(Place::FileForNow { path: keys.path.clone(), why: Fallback::Failed }));
        assert_eq!(r.moved, ["steam-web-api-key"]);
        assert!(r.notice.is_some() && r.problems.is_empty(), "{r:?}");
        assert_eq!(keys.read_all().unwrap(), map(&[("steam-web-api-key", "TESTKEY123")]));
    }
}

/// Neither the keyring nor the keys file takes a key from config.toml: it isn't counted as moved
/// (so config.toml keeps it), the trouble is said once in plain words, and the key moves once
/// the file can be written.
#[test]
fn a_key_nothing_takes_stays_in_config_toml() {
    use std::os::unix::fs::PermissionsExt;
    for shared in
        [Shared { create_fails: true, ..Default::default() }, Shared { readback_wrong: true, ..Default::default() }]
    {
        let Some(mock) = Mock::start(shared) else { return };
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("lodestar");
        std::fs::create_dir(&settings).unwrap();
        let mode = |m| std::fs::set_permissions(&settings, std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o500);
        let wanted = map(&[("steam-web-api-key", "TESTKEY-stays")]);
        let k = keeper(&mock, &settings, wanted.clone());
        let r = next(&k);
        assert!(r.moved.is_empty(), "{r:?}");
        let [problem] = r.problems.as_slice() else { panic!("{r:?}") };
        assert!(problem.contains("your Steam Web API key") && problem.contains("stays in config.toml"), "{problem}");
        assert!(!problem.contains("TESTKEY") && !problem.contains("Lodestar:") && !problem.contains("freedesktop"));
        // Saving the settings tries again: the same words, so no second notice.
        k.sync(wanted.clone());
        let again = next(&k);
        assert!(again.moved.is_empty() && again.problems == r.problems, "{again:?}");
        mode(0o700);
        k.sync(wanted.clone());
        let r = next(&k);
        assert_eq!(r.moved, ["steam-web-api-key"], "{r:?}");
        assert!(r.problems.is_empty(), "{r:?}");
    }
}

/// A keyring that stops answering holds the start up for one call's time limit, not for one per
/// key, and the keys go to the private file meanwhile.
#[test]
fn a_keyring_that_does_not_answer_holds_up_the_start_only_once() {
    let mut shared = Shared { hang_secrets: true, ..Default::default() };
    shared.next = 2;
    shared.items.insert(1, item("steam-web-api-key", "TESTKEY123"));
    shared.items.insert(2, item("romm-token", "TESTKEY-rmm"));
    let Some(mock) = Mock::start(shared) else { return };
    let dir = tempfile::tempdir().unwrap();
    let t0 = Instant::now();
    let k = keeper(&mock, dir.path(), map(&[("igdb-client-id", "TESTKEY-igdb"), ("thegamesdb-key", "TESTKEY-tgdb")]));
    let r = next(&k);
    let took = t0.elapsed();
    assert!(took < service::CALL_TIMEOUT * 2, "{took:?}");
    let keys = file::KeysFile::in_dir(dir.path());
    assert_eq!(r.place, Some(Place::FileForNow { path: keys.path.clone(), why: Fallback::Failed }));
    assert!(r.notice.is_some(), "{r:?}");
    assert_eq!(r.moved.len(), 2, "{r:?}");
    assert_eq!(keys.read_all().unwrap().len(), 2);
}

/// A keyring that was never set up (no default collection): nothing is asked at start, with keys
/// to move or without; keys go to the private file, and Settings' button sets one up (the
/// desktop asks) and moves them in.
#[test]
fn a_keyring_never_set_up_is_left_alone_until_asked() {
    let Some(mock) = Mock::start(Shared { no_default: true, accept_create: true, ..Default::default() }) else {
        return;
    };
    let not_set_up = |dir: &Path| Some(Place::FileForNow { path: dir.join("secrets.toml"), why: Fallback::NotSetUp });
    // No keys at all.
    let empty = tempfile::tempdir().unwrap();
    let r = next(&keeper(&mock, empty.path(), BTreeMap::new()));
    assert_eq!(r.place, not_set_up(empty.path()));
    assert!(r.loaded && !r.waiting && r.notice.is_none() && r.problems.is_empty(), "{r:?}");
    // Keys to move out of config.toml: into the private file, still nothing asked.
    let dir = tempfile::tempdir().unwrap();
    let k = keeper(&mock, dir.path(), map(&[("steam-web-api-key", "TESTKEY123")]));
    let r = next(&k);
    assert_eq!(r.place, not_set_up(dir.path()));
    assert_eq!(r.moved, ["steam-web-api-key"]);
    assert_eq!(mock.state.lock().create_prompts, 0);
    // Settings' button: the desktop asks, the user says yes, the keys move in.
    k.use_keyring();
    assert!(next(&k).waiting);
    let r = next(&k);
    assert_eq!(r.place, Some(Place::Keyring(None)));
    assert!(r.loaded && r.problems.is_empty(), "{r:?}");
    assert_eq!(mock.state.lock().create_prompts, 1);
    assert_eq!(mock.stored()["steam-web-api-key"].1, "TESTKEY123");
    assert!(!dir.path().join("secrets.toml").exists());
}

/// Quitting while a key is on its way to the keyring (the desktop still asking to unlock it):
/// the key waits in the private file, and the next start moves it in. It never leaves with the
/// process.
#[test]
fn quitting_keeps_a_key_still_on_its_way() {
    let Some(mock) = Mock::start(Shared { locked: true, hang_prompts: true, ..Default::default() }) else { return };
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    // A locked keyring without Lodestar's keys: nothing asked at start; saving a key asks.
    st.start_secrets(Some(mock.bus()), false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.secrets.ready));
    st.config.achievements.steam_web_api_key = Some("TESTKEY-quit".into());
    st.save_config();
    assert!(st.poll_until(Duration::from_secs(20), |st| st.keys_place_text().0.starts_with("Waiting")));
    st.finish_secrets();
    let keys = file::KeysFile::in_dir(&st.paths.config_dir);
    assert_eq!(keys.read_all().unwrap(), map(&[("steam-web-api-key", "TESTKEY-quit")]));
    let config = st.paths.config_file();
    assert!(!std::fs::read_to_string(&config).unwrap().contains("TESTKEY"));
    // The next start, where the user unlocks the keyring: the key moves in.
    {
        let mut s = mock.state.lock();
        s.hang_prompts = false;
        s.accept_unlock = true;
    }
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.config = Config::load_file(&config);
    st.start_secrets(Some(mock.bus()), false);
    let back = |st: &crate::app::AppState| st.config.achievements.steam_web_api_key.as_deref() == Some("TESTKEY-quit");
    assert!(st.poll_until(Duration::from_secs(20), back));
    assert_eq!(mock.stored()["steam-web-api-key"].1, "TESTKEY-quit");
    assert!(!keys.exists());
}

/// config.toml remembers which keys are in the keyring (names only), so a keyring that hides
/// its items while locked (as KDE Wallet may when closed) is still unlocked at start to read
/// them. An older Lodestar ignores the list.
#[test]
fn the_names_in_the_keyring_are_remembered_for_a_keyring_that_hides_them() {
    let Some(mock) = Mock::start(Shared { hide_when_locked: true, accept_unlock: true, ..Default::default() }) else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.start_secrets(Some(mock.bus()), false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.secrets.ready));
    st.config.achievements.steam_web_api_key = Some("TESTKEY-hidden".into());
    st.save_config();
    let names = std::collections::BTreeSet::from(["steam-web-api-key".to_string()]);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.config.keys_in_keyring == names));
    let config = st.paths.config_file();
    let text = std::fs::read_to_string(&config).unwrap();
    assert!(text.contains("keys_in_keyring") && !text.contains("TESTKEY"), "{text}");
    // The next session: the keyring is locked and shows nothing; the list gets it unlocked.
    mock.state.lock().locked = true;
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.config = Config::load_file(&config);
    st.start_secrets(Some(mock.bus()), false);
    let back =
        |st: &crate::app::AppState| st.config.achievements.steam_web_api_key.as_deref() == Some("TESTKEY-hidden");
    assert!(st.poll_until(Duration::from_secs(20), back));
    assert_eq!(mock.state.lock().unlock_prompts, 1);
}

/// A keys file that isn't valid next to a keyring that works: the notice says that changed keys
/// go to the keyring (not that they are lost at closing), and the file's trouble is logged once,
/// not once per key moved.
#[test]
fn a_broken_keys_file_next_to_a_working_keyring_is_said_once() {
    super::tests::secrets_log();
    let Some(mock) = Mock::start(Shared::default()) else { return };
    let dir = tempfile::tempdir().unwrap();
    let keys = file::KeysFile::in_dir(dir.path());
    std::fs::write(&keys.path, "[keys]\nromm-token = \"x\n").unwrap();
    let k = keeper(&mock, dir.path(), map(&[("steam-web-api-key", "TESTKEY123"), ("romm-password", "TESTKEY-pass")]));
    let r = next(&k);
    assert_eq!(r.place, Some(Place::Keyring(None)));
    assert_eq!(r.moved.len(), 2, "{r:?}");
    let [problem] = r.problems.as_slice() else { panic!("{r:?}") };
    assert!(problem.contains("line 2 of") && problem.contains("kept in your desktop's keyring"), "{problem}");
    assert!(!problem.contains("until Lodestar closes"), "{problem}");
    let at = keys.path.display().to_string();
    let lines: Vec<String> = super::tests::secrets_log().lock().iter().filter(|l| l.contains(&at)).cloned().collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
}

/// Lodestar's items as (collection, name, value).
fn items_by_collection(mock: &Mock) -> Vec<(&'static str, String, String)> {
    let s = mock.state.lock();
    s.items
        .values()
        .map(|i| (i.collection, i.attrs["name"].clone(), String::from_utf8(i.value.clone()).unwrap()))
        .collect()
}

/// The user made another collection the default after Lodestar stored its keys, and the old one
/// is locked while the new default is open: the old one is unlocked once, and its keys move into
/// the default, so the next start asks nothing.
#[test]
fn keys_in_a_collection_that_is_no_longer_the_default_move_into_it() {
    let mut shared = Shared { old_locked: true, accept_unlock: true, ..Default::default() };
    shared.next = 1;
    shared.items.insert(1, item_in(OLD, "steam-web-api-key", "TESTKEY123"));
    let Some(mock) = Mock::start(shared) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper(&mock, dir.path(), BTreeMap::new());
    assert!(next(&k).waiting, "its items are locked: the desktop is asked");
    let r = next(&k);
    assert_eq!(r.place, Some(Place::Keyring(None)));
    assert_eq!(r.holds.unwrap(), map(&[("steam-web-api-key", "TESTKEY123")]));
    assert_eq!(items_by_collection(&mock), [(LOGIN, "steam-web-api-key".into(), "TESTKEY123".into())]);
    assert_eq!(mock.state.lock().unlock_prompts, 1);
    drop(k);
    // The next login: the old collection is locked again, and has nothing of Lodestar's.
    mock.state.lock().old_locked = true;
    let k = keeper(&mock, dir.path(), BTreeMap::new());
    let r = next(&k);
    assert!(r.loaded && !r.waiting, "{r:?}");
    assert_eq!(r.holds.unwrap(), map(&[("steam-web-api-key", "TESTKEY123")]));
    assert_eq!(mock.state.lock().unlock_prompts, 1, "nothing asked");
    // Cleared in Settings, another key typed.
    k.sync(map(&[("romm-token", "TESTKEY-rmm")]));
    assert!(next(&k).problems.is_empty());
    assert_eq!(items_by_collection(&mock), [(LOGIN, "romm-token".into(), "TESTKEY-rmm".into())]);
}

/// The default collection is open and the user says no to unlocking the old one: keys still go
/// to the default (not to the private file), and changing one asks nothing more.
#[test]
fn leaving_another_collection_locked_keeps_the_open_default_in_use() {
    super::tests::secrets_log();
    let mut shared = Shared { old_locked: true, accept_unlock: false, ..Default::default() };
    shared.next = 1;
    shared.items.insert(1, item_in(OLD, "steam-web-api-key", "TESTKEY-old"));
    let Some(mock) = Mock::start(shared) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper(&mock, dir.path(), map(&[("romm-token", "TESTKEY-rmm")]));
    assert!(next(&k).waiting);
    let r = next(&k);
    assert_eq!(r.place, Some(Place::Keyring(None)));
    assert!(r.loaded && r.problems.is_empty(), "{r:?}");
    assert_eq!(r.moved, ["romm-token"]);
    assert_eq!(r.holds.unwrap(), map(&[("romm-token", "TESTKEY-rmm")]));
    assert!(!file::KeysFile::in_dir(dir.path()).exists());
    k.sync(map(&[("romm-token", "TESTKEY-rmm"), ("steam-web-api-key", "TESTKEY-new")]));
    assert!(next(&k).problems.is_empty());
    assert_eq!(mock.state.lock().unlock_prompts, 1, "nothing asked again");
    let mut stored = items_by_collection(&mock);
    stored.sort();
    assert_eq!(
        stored,
        [
            (LOGIN, "romm-token".into(), "TESTKEY-rmm".into()),
            (LOGIN, "steam-web-api-key".into(), "TESTKEY-new".into()),
            (OLD, "steam-web-api-key".into(), "TESTKEY-old".into()),
        ]
    );
    // The locked old copy is left alone, not tried and warned about.
    let log = super::tests::secrets_log().lock();
    assert!(log.iter().any(|l| l.contains("older copy of steam-web-api-key stays (its collection is locked)")));
    assert!(!log.iter().any(|l| l.contains("removing an older copy of steam-web-api-key")), "{log:?}");
}

/// check-4's probe, through the app: the old collection stays locked at start, and the user
/// types a Steam key and clears it. Removing it asks to unlock the old collection; they say no
/// and are told a copy is still there. A later start where they say no again leaves it unused;
/// one where they unlock it never brings the key back, and removes that copy.
#[test]
fn a_cleared_key_never_comes_back_from_a_locked_collection() {
    let mut shared = Shared { old_locked: true, accept_unlock: false, ..Default::default() };
    shared.next = 1;
    shared.items.insert(1, item_in(OLD, "steam-web-api-key", "TESTKEY-old"));
    let Some(mock) = Mock::start(shared) else { return };
    let tmp = tempfile::tempdir().unwrap();
    let wait = Duration::from_secs(20);
    let settled = |st: &crate::app::AppState| st.secrets.ready && !st.keys_place_text().0.starts_with("Waiting");
    let start = |mock: &Mock| {
        let mut st = crate::app::AppState::for_test(tmp.path());
        st.config = Config::load(&st.paths);
        st.start_secrets(Some(mock.bus()), false);
        assert!(st.poll_until(wait, settled));
        st
    };
    let mut st = start(&mock);
    st.config.achievements.steam_web_api_key = Some("TESTKEY-new".into());
    st.save_config();
    assert!(st.poll_until(wait, |_| items_by_collection(&mock).len() == 2));
    st.config.achievements.steam_web_api_key = None;
    st.save_config();
    let cleared = std::collections::BTreeSet::from(["steam-web-api-key".to_string()]);
    assert!(st.poll_until(wait, |st| st.config.keys_cleared == cleared));
    assert_eq!(mock.state.lock().unlock_prompts, 2, "asked to unlock the old collection for the removal");
    let line = st.keys_place_text().0;
    assert!(line.contains("your Steam Web API key") && line.contains("an old copy is still there"), "{line}");
    assert_eq!(items_by_collection(&mock), [(OLD, "steam-web-api-key".into(), "TESTKEY-old".into())]);
    let text = std::fs::read_to_string(st.paths.config_file()).unwrap();
    assert!(text.contains("keys_cleared") && !text.contains("TESTKEY"), "{text}");
    // Saying no again: the copy stays out of use.
    let st = start(&mock);
    assert_eq!(st.config.achievements.steam_web_api_key, None);
    assert_eq!(st.config.keys_cleared, cleared);
    // Unlocking it: the copy goes, and with it the note.
    mock.state.lock().accept_unlock = true;
    let mut st = start(&mock);
    assert!(st.poll_until(wait, |st| st.config.keys_cleared.is_empty()));
    assert_eq!(st.config.achievements.steam_web_api_key, None, "a key the user cleared came back");
    assert!(items_by_collection(&mock).is_empty());
    assert_eq!(mock.state.lock().unlock_prompts, 4);
}

/// Clearing a key whose older copy is in a locked collection: when the user unlocks it for the
/// removal, every copy goes and nothing is left to say.
#[test]
fn clearing_a_key_unlocks_an_old_collection_to_remove_its_copy() {
    let mut shared = Shared { old_locked: true, accept_unlock: false, ..Default::default() };
    shared.next = 1;
    shared.items.insert(1, item_in(OLD, "steam-web-api-key", "TESTKEY-old"));
    let Some(mock) = Mock::start(shared) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper(&mock, dir.path(), map(&[("steam-web-api-key", "TESTKEY-new")]));
    assert!(next(&k).waiting);
    assert_eq!(next(&k).moved, ["steam-web-api-key"]);
    mock.state.lock().accept_unlock = true;
    k.sync(BTreeMap::new());
    let r = next(&k);
    assert!(r.problems.is_empty(), "{r:?}");
    assert_eq!(r.cleared, Some(Default::default()));
    assert!(items_by_collection(&mock).is_empty());
    assert_eq!(mock.state.lock().unlock_prompts, 2);
}

/// A key cleared while its old copy stays locked away, then typed again: the new key is the
/// user's, so it leaves the cleared list, and a later start that unlocks the old collection
/// keeps it and removes only the old copy.
#[test]
fn a_key_typed_again_after_clearing_wins_over_the_old_copy() {
    let mut shared = Shared { old_locked: true, accept_unlock: false, ..Default::default() };
    shared.next = 1;
    shared.items.insert(1, item_in(OLD, "steam-web-api-key", "TESTKEY-old"));
    let Some(mock) = Mock::start(shared) else { return };
    let tmp = tempfile::tempdir().unwrap();
    let wait = Duration::from_secs(20);
    let settled = |st: &crate::app::AppState| st.secrets.ready && !st.keys_place_text().0.starts_with("Waiting");
    let start = |mock: &Mock| {
        let mut st = crate::app::AppState::for_test(tmp.path());
        st.config = Config::load(&st.paths);
        st.start_secrets(Some(mock.bus()), false);
        assert!(st.poll_until(wait, settled));
        st
    };
    let mut st = start(&mock);
    st.config.achievements.steam_web_api_key = Some("TESTKEY-new".into());
    st.save_config();
    assert!(st.poll_until(wait, |_| items_by_collection(&mock).len() == 2));
    st.config.achievements.steam_web_api_key = None;
    st.save_config();
    assert!(st.poll_until(wait, |st| !st.config.keys_cleared.is_empty()));
    st.config.achievements.steam_web_api_key = Some("TESTKEY-newer".into());
    st.save_config();
    assert!(st.poll_until(wait, |st| st.config.keys_cleared.is_empty()), "typing it again takes it off the list");
    assert_eq!(st.config.keys_in_keyring, names(&["steam-web-api-key"]), "and keeps it recorded");
    st.finish_secrets();
    drop(st);
    mock.state.lock().accept_unlock = true;
    let mut st = start(&mock);
    assert!(st.poll_until(wait, |_| items_by_collection(&mock).len() == 1));
    assert_eq!(st.config.achievements.steam_web_api_key.as_deref(), Some("TESTKEY-newer"));
    assert_eq!(items_by_collection(&mock), [(LOGIN, "steam-web-api-key".into(), "TESTKEY-newer".into())]);
    let text = std::fs::read_to_string(st.paths.config_file()).unwrap();
    assert!(!text.contains("TESTKEY"), "{text}");
}

/// The keyring is left locked at start (keys go to the keys file), and the user types a key
/// and clears it. Lodestar never read the keyring this run, so the names config.toml recorded
/// say a copy is there: it is noted as cleared, and a later start that unlocks the keyring
/// never brings it back.
#[test]
fn a_key_cleared_while_the_keyring_was_left_locked_never_comes_back() {
    let mut shared = Shared { locked: true, accept_unlock: false, ..Default::default() };
    shared.next = 1;
    shared.items.insert(1, item_in(LOGIN, "steam-web-api-key", "TESTKEY-before"));
    let Some(mock) = Mock::start(shared) else { return };
    let tmp = tempfile::tempdir().unwrap();
    crate::test_support::write_file(
        &tmp.path().join("config").join("config.toml"),
        "keys_in_keyring = [\"steam-web-api-key\"]\n",
    );
    let wait = Duration::from_secs(20);
    let settled = |st: &crate::app::AppState| st.secrets.ready && !st.keys_place_text().0.starts_with("Waiting");
    let start = |mock: &Mock| {
        let mut st = crate::app::AppState::for_test(tmp.path());
        st.config = Config::load(&st.paths);
        st.start_secrets(Some(mock.bus()), false);
        assert!(st.poll_until(wait, settled));
        st
    };
    let mut st = start(&mock);
    assert_eq!(st.config.achievements.steam_web_api_key, None);
    st.config.achievements.steam_web_api_key = Some("TESTKEY-typed".into());
    st.save_config();
    let file = super::file::KeysFile::in_dir(&st.paths.config_dir);
    assert!(st.poll_until(wait, |_| file.read_all().is_ok_and(|m| m.contains_key("steam-web-api-key"))));
    st.config.achievements.steam_web_api_key = None;
    st.save_config();
    let cleared = std::collections::BTreeSet::from(["steam-web-api-key".to_string()]);
    assert!(st.poll_until(wait, |st| st.config.keys_cleared == cleared), "the recorded copy is noted");
    st.finish_secrets();
    drop(st);
    mock.state.lock().accept_unlock = true;
    let mut st = start(&mock);
    assert!(st.poll_until(wait, |st| st.config.keys_cleared.is_empty()));
    assert_eq!(st.config.achievements.steam_web_api_key, None, "the key from before came back");
    assert!(items_by_collection(&mock).is_empty());
    // The user cleared it: the keyring isn't said to have kept it back, now or at a later start.
    assert_eq!(st.keyring_missing_text(), None);
    assert!(st.config.keys_in_keyring.is_empty());
    st.finish_secrets();
    drop(st);
    let st = start(&mock);
    assert_eq!(st.keyring_missing_text(), None);
}

/// A keyring that keeps a second copy instead of replacing an item (or still has an older one):
/// reading takes the newest, and storing a key leaves one copy of it.
#[test]
fn the_newest_copy_of_a_key_wins_and_storing_leaves_one() {
    let mut shared = Shared { never_replace: true, ..Default::default() };
    // The older copy comes first in the keyring's answers.
    shared.items.insert(1, MockItem { modified: 1, ..item("steam-web-api-key", "TESTKEY-old") });
    shared.items.insert(2, MockItem { modified: 5, ..item("steam-web-api-key", "TESTKEY-new") });
    shared.next = 2;
    shared.clock = 5;
    let Some(mock) = Mock::start(shared) else { return };
    let k = Keyring::open(service::connect(&mock.bus()).unwrap().unwrap(), "lodestar").unwrap();
    assert_eq!(k.read_all().unwrap(), map(&[("steam-web-api-key", "TESTKEY-new")]));
    assert_eq!(
        k.put("steam-web-api-key", &label("steam-web-api-key"), "TESTKEY-newer").unwrap(),
        service::Answer::Done
    );
    let copies: Vec<Vec<u8>> = mock.state.lock().items.values().map(|i| i.value.clone()).collect();
    assert_eq!(copies, [b"TESTKEY-newer".to_vec()]);
    assert_eq!(k.read_all().unwrap(), map(&[("steam-web-api-key", "TESTKEY-newer")]));
}

/// Quitting stopped waiting while the desktop still asked to unlock the keyring, and kept the
/// newest key in the private file. The user's late "no" sends the secrets thread to that file
/// with the older key: it must leave the file alone.
#[test]
fn a_late_answer_after_quitting_never_overwrites_the_kept_key() {
    let (shown, prompt_shown) = crossbeam_channel::unbounded();
    let Some(mock) = Mock::start(Shared { locked: true, hang_prompts: true, shown: Some(shown), ..Default::default() })
    else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (woke, wakes) = crossbeam_channel::unbounded();
    let k = Keeper::start(Start {
        bus: Some(mock.bus()),
        config_dir: dir.path().to_path_buf(),
        application: "lodestar".into(),
        from_config: BTreeMap::new(),
        recorded: Default::default(),
        cleared: Default::default(),
        dismissed: Default::default(),
        watch_for: Duration::ZERO,
        own_file: false,
        wake: Box::new(move || {
            let _ = woke.send(());
        }),
    });
    assert!(next(&k).loaded);
    k.sync(map(&[("steam-web-api-key", "TESTKEY-older")]));
    prompt_shown.recv_timeout(Duration::from_secs(20)).expect("the unlock prompt");
    let (finished, _) = k.finish(Duration::from_millis(100));
    assert!(!finished);
    keep_for_later(dir.path(), &map(&[("steam-web-api-key", "TESTKEY-newest")])).unwrap();
    // The user says no now: the thread falls back to the file, and must not write there.
    while wakes.try_recv().is_ok() {}
    let prompt = format!("{ROOT}/prompt/{}", mock.state.lock().prompts);
    let iface = mock.conn.object_server().interface::<_, Prompt>(prompt.as_str()).unwrap();
    zbus::block_on(Prompt::completed(iface.signal_emitter(), true, Value::from(vec![path(LOGIN)]))).unwrap();
    wakes.recv_timeout(Duration::from_secs(20)).expect("the thread's report after the answer");
    let keys = file::KeysFile::in_dir(dir.path());
    assert_eq!(keys.read_all().unwrap(), map(&[("steam-web-api-key", "TESTKEY-newest")]));
}

/// A stand-in keyring holding `items` (name, value) in the default collection.
fn holding(items: &[(&str, &str)]) -> Shared {
    let mut shared = Shared { next: items.len() as u32, ..Default::default() };
    for (n, (name, value)) in (1..).zip(items) {
        shared.items.insert(n, item(name, value));
    }
    shared
}

/// A keeper on `bus` that remembers `recorded` in the keyring and waits `watch_for` for one.
fn keeper_on(bus: &PrivateBus, config_dir: &Path, recorded: &[&str], watch_for: Duration) -> Keeper {
    Keeper::start(Start {
        bus: Some(Bus::Address(bus.address.clone())),
        config_dir: config_dir.to_path_buf(),
        application: "lodestar".into(),
        from_config: BTreeMap::new(),
        recorded: recorded.iter().map(|n| n.to_string()).collect(),
        cleared: Default::default(),
        dismissed: Default::default(),
        watch_for,
        own_file: false,
        wake: Box::new(|| {}),
    })
}

fn names(v: &[&str]) -> BTreeSet<String> {
    v.iter().map(|n| n.to_string()).collect()
}

/// The watch hears a keyring that starts after it, and one that is running already; dropping
/// it ends its thread.
#[test]
fn a_watch_hears_a_keyring_come_up() {
    let Some(bus) = PrivateBus::start() else { return };
    let addr = Bus::Address(bus.address.clone());
    let (tx, rx) = crossbeam_channel::bounded(1);
    let watch = service::watch(&addr, tx).unwrap();
    assert!(rx.try_recv().is_err(), "nothing is running yet");
    let mock = Mock::serve(bus, Shared::default());
    rx.recv_timeout(Duration::from_secs(20)).expect("the keyring coming up is heard");
    drop(watch);
    // Already running: heard at once.
    let (tx, rx) = crossbeam_channel::bounded(1);
    let watch = service::watch(&mock.bus(), tx).unwrap();
    rx.recv_timeout(Duration::from_secs(20)).expect("a running keyring is heard at once");
    // Dropping one that heard nothing yet returns (its thread ends with the connection).
    let Some(quiet) = PrivateBus::start() else { return };
    let (tx, _rx) = crossbeam_channel::bounded(1);
    let waiting = service::watch(&Bus::Address(quiet.address.clone()), tx).unwrap();
    let (done_tx, done) = crossbeam_channel::bounded(1);
    std::thread::spawn(move || {
        drop(waiting);
        drop(watch);
        let _ = done_tx.send(());
    });
    done.recv_timeout(Duration::from_secs(20)).expect("dropping a watch ends it");
}

/// A keyring that takes its name before it can open a session (still starting): nothing is said
/// then, and it is looked at again a moment later and read.
#[test]
fn a_keyring_that_comes_up_before_it_is_ready_is_looked_at_again() {
    let Some(bus) = PrivateBus::start() else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&bus, dir.path(), &["steam-web-api-key"], Duration::from_secs(60));
    assert!(next(&k).watching);
    let mock = Mock::serve(bus, Shared { not_ready: true, ..holding(&[("steam-web-api-key", "TESTKEY123")]) });
    // Heard (it refused a session), and still waited for: no report until it can be read, and
    // that is when it is looked at again, two seconds later (not at once, over and over).
    let t0 = Instant::now();
    while mock.state.lock().refused == 0 {
        assert!(t0.elapsed() < Duration::from_secs(20), "the keyring coming up is looked at");
        std::thread::sleep(Duration::from_millis(10));
    }
    let refused = Instant::now();
    mock.state.lock().not_ready = false;
    let r = next(&k);
    assert!(refused.elapsed() >= Duration::from_millis(1500), "looked at again after {:?}", refused.elapsed());
    assert_eq!(mock.state.lock().refused, 1);
    assert_eq!(r.place, Some(Place::Keyring(None)));
    assert!(r.loaded && !r.watching, "{r:?}");
    assert_eq!(r.holds.unwrap(), map(&[("steam-web-api-key", "TESTKEY123")]));
}

/// A keyring that has its name but refuses a session for the whole wait: it is looked at again
/// every two seconds, and its refusal is logged as a warning once, not each time.
#[test]
fn a_keyring_that_keeps_refusing_is_warned_about_once() {
    super::tests::secrets_log();
    let tag = " (a test's keyring that keeps refusing)";
    let Some(mock) = Mock::start(Shared { not_ready: true, refusal: tag, ..Default::default() }) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&mock.bus, dir.path(), &["steam-web-api-key"], Duration::from_secs(60));
    assert!(next(&k).watching);
    let t0 = Instant::now();
    while mock.state.lock().refused < 3 {
        assert!(t0.elapsed() < Duration::from_secs(30), "looked at again");
        std::thread::sleep(Duration::from_millis(20));
    }
    let count = |lines: &[String]| lines.iter().filter(|l| l.contains(tag)).count();
    assert!(count(&super::tests::secrets_log().lock()) >= 2);
    assert_eq!(count(&super::tests::secrets_warnings().lock()), 1);
}

/// The tester's login: Lodestar starts before the keyring (not on the bus, and the bus can't
/// start it). Keys go to the private file meanwhile; when the keyring comes up, it is read as the
/// next start would, and the key typed meanwhile moves into it.
#[test]
fn a_keyring_that_starts_after_lodestar_is_read_when_it_comes_up() {
    let Some(bus) = PrivateBus::start() else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&bus, dir.path(), &["steam-web-api-key"], Duration::from_secs(60));
    let r = next(&k);
    let keys = file::KeysFile::in_dir(dir.path());
    assert_eq!(r.place, Some(Place::File(keys.path.clone())));
    assert!(r.loaded && r.watching && r.missing.is_none() && r.notice.is_none(), "{r:?}");
    assert_eq!(r.in_keyring, None, "the record of the keyring's keys is kept");
    // A key typed while the keyring isn't there goes to the private file.
    k.sync(map(&[("thegamesdb-key", "TESTKEY-tgdb")]));
    assert!(next(&k).problems.is_empty());
    assert_eq!(keys.read_all().unwrap(), map(&[("thegamesdb-key", "TESTKEY-tgdb")]));
    let shared = holding(&[("steam-web-api-key", "TESTKEY123")]);
    let mock = Mock::serve(bus, shared);
    let r = next(&k);
    assert_eq!(r.place, Some(Place::Keyring(None)));
    assert!(r.loaded && !r.watching && r.missing.is_none() && r.problems.is_empty(), "{r:?}");
    assert_eq!(r.holds.unwrap(), map(&[("steam-web-api-key", "TESTKEY123"), ("thegamesdb-key", "TESTKEY-tgdb")]));
    assert_eq!(r.in_keyring, Some(names(&["steam-web-api-key", "thegamesdb-key"])));
    assert_eq!(mock.stored()["thegamesdb-key"].1, "TESTKEY-tgdb");
    assert!(!keys.exists());
}

/// A bus that lists a keyring it can't start (a service file whose program is gone): asking it
/// fails, and the keyring that comes up later is read too.
#[test]
fn a_keyring_the_bus_cannot_start_yet_is_waited_for_too() {
    let Some(bus) = PrivateBus::listing_broken("org.freedesktop.secrets") else { return };
    assert!(service::connect(&Bus::Address(bus.address.clone())).unwrap().is_some(), "listed as one it can start");
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&bus, dir.path(), &["steam-web-api-key"], Duration::from_secs(60));
    let r = next(&k);
    let keys = file::KeysFile::in_dir(dir.path());
    assert_eq!(r.place, Some(Place::FileForNow { path: keys.path.clone(), why: Fallback::Failed }));
    assert!(r.watching && r.missing.is_none(), "{r:?}");
    assert!(r.notice.is_none(), "not said while waiting for it: {r:?}");
    let shared = holding(&[("steam-web-api-key", "TESTKEY123")]);
    let _mock = Mock::serve(bus, shared);
    let r = next(&k);
    assert_eq!(r.place, Some(Place::Keyring(None)));
    assert!(r.loaded && r.missing.is_none(), "{r:?}");
    assert_eq!(r.holds.unwrap(), map(&[("steam-web-api-key", "TESTKEY123")]));
}

/// The app with keys recorded in the keyring, waiting `watch_for` for one on `bus`.
fn app_on(root: &Path, bus: Bus, recorded: &[&str], watch_for: Duration) -> crate::app::AppState {
    let mut st = crate::app::AppState::for_test(root);
    st.config.keys_in_keyring = names(recorded);
    st.secrets.watch_for = Some(watch_for);
    st.start_secrets(Some(bus), false);
    st
}

fn toasts_with(st: &crate::app::AppState, words: &str) -> usize {
    st.toasts.iter().filter(|t| t.text.contains(words)).count()
}

/// Dismiss under the keys a keyring that isn't running didn't give back: Settings still says the
/// keyring isn't running (not that the desktop has none) and offers to try it again.
#[test]
fn after_dismiss_settings_still_says_the_keyring_isnt_running() {
    let Some(bus) = PrivateBus::start() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.config.wallet_program = Some("kde".into());
    st.config.keys_in_keyring = names(&["steam-web-api-key"]);
    st.secrets.watch_for = Some(Duration::ZERO);
    st.start_secrets(Some(Bus::Address(bus.address.clone())), false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.keyring_missing_text().is_some()));
    st.dismiss_keyring_missing();
    assert!(st.poll_until(Duration::from_secs(20), |st| st.keyring_missing_text().is_none()));
    assert_eq!(st.config.keys_dismissed, names(&["steam-web-api-key"]));
    assert_eq!(st.config.keys_in_keyring, names(&["steam-web-api-key"]), "still recorded");
    let (line, button) = st.keys_place_text();
    assert!(line.starts_with("Your desktop's keyring isn't running"), "{line}");
    assert_eq!(button, Some("Try the keyring again"));
}

/// The tester's login through the app: Settings says it waits for the keyring, and when the
/// keyring comes up its keys fill the settings, with nothing said about missing keys.
#[test]
fn the_app_fills_in_the_keys_of_a_keyring_that_comes_up_late() {
    let Some(bus) = PrivateBus::start() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let mut st = app_on(tmp.path(), Bus::Address(bus.address.clone()), &["steam-web-api-key"], Duration::from_secs(60));
    assert!(st.poll_until(Duration::from_secs(20), |st| st.secrets.ready));
    let (text, button) = st.keys_place_text();
    assert!(text.starts_with("Waiting for your desktop's keyring to start"), "{text}");
    assert_eq!(button, None);
    let shared = holding(&[("steam-web-api-key", "TESTKEY123")]);
    let _mock = Mock::serve(bus, shared);
    let back = |st: &crate::app::AppState| st.config.achievements.steam_web_api_key.as_deref() == Some("TESTKEY123");
    assert!(st.poll_until(Duration::from_secs(20), back));
    assert_eq!(st.keys_place_text().0, "Kept in your desktop's keyring");
    assert_eq!(st.keyring_missing_text(), None);
    assert_eq!(
        toasts_with(&st, "keyring"),
        0,
        "nothing to say: {:?}",
        st.toasts.iter().map(|t| &t.text).collect::<Vec<_>>()
    );
}

/// Settings' line about where keys go while the keyring Lodestar used is away: waiting for one
/// the bus lists but can't start ("to respond"), and once every key it didn't give back was typed
/// again, the plain line with its button.
#[test]
fn settings_line_while_the_keyring_is_away() {
    let Some(bus) = PrivateBus::listing_broken("org.freedesktop.secrets") else { return };
    let tmp = tempfile::tempdir().unwrap();
    let mut st = app_on(tmp.path(), Bus::Address(bus.address.clone()), &["steam-web-api-key"], Duration::from_secs(60));
    assert!(st.poll_until(Duration::from_secs(20), |st| st.secrets.ready));
    let (text, button) = st.keys_place_text();
    assert!(text.starts_with("Waiting for your desktop's keyring to respond. Meanwhile"), "{text}");
    assert_eq!(button, None);
    let Some(bus) = PrivateBus::start() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let mut st = app_on(tmp.path(), Bus::Address(bus.address.clone()), &["steam-web-api-key"], Duration::ZERO);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.keyring_missing_text().is_some()));
    st.config.achievements.steam_web_api_key = Some("TESTKEY-new".into());
    st.save_config();
    assert_eq!(st.keyring_missing_text(), None);
    assert_eq!(
        st.keys_place_text(),
        (
            "Your desktop's keyring isn't running, so keys you change are kept for now in a private file only your \
             account can read"
                .into(),
            Some("Try the keyring again")
        )
    );
}

/// Clearing a key config.toml says the keyring holds while no keyring is on the bus: the keys
/// file loses it, and Settings says neither that the keyring stopped answering (there is none to
/// answer) nor that a copy is still there (none was seen); any copy is removed at a start that
/// reaches the keyring.
#[test]
fn clearing_a_key_without_a_keyring_says_no_keyring_stopped_answering() {
    let Some(bus) = PrivateBus::start() else { return };
    let dir = tempfile::tempdir().unwrap();
    let keys = file::KeysFile::in_dir(dir.path());
    keys.put("steam-web-api-key", "TESTKEY123").unwrap();
    let k = keeper_on(&bus, dir.path(), &["steam-web-api-key"], Duration::ZERO);
    assert_eq!(next(&k).place, Some(Place::File(keys.path.clone())));
    k.sync(BTreeMap::new());
    let r = next(&k);
    assert_eq!(r.place, Some(Place::File(keys.path.clone())), "{r:?}");
    assert!(r.notice.is_none() && r.problems.is_empty(), "{r:?}");
    assert_eq!(r.cleared, Some(names(&["steam-web-api-key"])));
    assert!(!keys.exists());
}

/// A keyring that gave back a key and then left the bus (found gone when tried again): clearing
/// that key says its copy is still there, but not that the keyring stopped answering (none is
/// there to answer).
#[test]
fn clearing_a_key_after_the_keyring_left_says_no_keyring_stopped_answering() {
    let Some(mock) = Mock::start(holding(&[("steam-web-api-key", "TESTKEY123")])) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&mock.bus, dir.path(), &["steam-web-api-key"], Duration::ZERO);
    assert_eq!(next(&k).place, Some(Place::Keyring(None)));
    mock.conn.release_name("org.freedesktop.secrets").unwrap();
    let (steam, rmm) = (("steam-web-api-key", "TESTKEY123"), ("romm-token", "TESTKEY-rmm"));
    k.sync(map(&[steam, rmm]));
    let r = next(&k);
    assert!(matches!(r.place, Some(Place::FileForNow { why: Fallback::Failed, .. })), "{r:?}");
    k.use_keyring();
    let r = next(&k);
    assert!(matches!(r.place, Some(Place::File(_))), "{r:?}");
    // The settings still hold the key: it goes to the file, and is cleared from there.
    k.sync(map(&[steam, rmm]));
    next(&k);
    k.sync(map(&[rmm]));
    let r = next(&k);
    assert!(matches!(r.place, Some(Place::File(_))), "{r:?}");
    assert!(r.notice.is_none(), "{r:?}");
    let [problem] = r.problems.as_slice() else { panic!("{r:?}") };
    assert!(problem.contains("an old copy is still there"), "{problem}");
}

/// A key the keyring answered without, typed again and cleared after the keyring stopped
/// answering: no copy was seen this run, so none is said to be still there. One the keyring did
/// give back, cleared the same way, is (Lodestar saw it and couldn't remove it).
#[test]
fn clearing_a_key_the_keyring_didnt_give_back_says_nothing_of_a_copy() {
    let Some(mock) = Mock::start(holding(&[("steam-web-api-key", "TESTKEY-old")])) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&mock.bus, dir.path(), &["steam-web-api-key", "igdb-client-id"], Duration::ZERO);
    let r = next(&k);
    assert_eq!(r.missing.map(|m| m.names), Some(names(&["igdb-client-id"])));
    mock.state.lock().create_fails = true;
    k.sync(map(&[("steam-web-api-key", "TESTKEY-old"), ("igdb-client-id", "TESTKEY-igdb")]));
    let r = next(&k);
    assert!(matches!(r.place, Some(Place::FileForNow { why: Fallback::Failed, .. })), "{r:?}");
    k.sync(map(&[("steam-web-api-key", "TESTKEY-old")]));
    let r = next(&k);
    assert!(r.problems.is_empty(), "{r:?}");
    assert_eq!(r.cleared, Some(names(&["igdb-client-id"])));
    k.sync(BTreeMap::new());
    let r = next(&k);
    let [problem] = r.problems.as_slice() else { panic!("{r:?}") };
    assert!(problem.contains("an old copy is still there"), "{problem}");
    assert_eq!(r.cleared, Some(names(&["igdb-client-id", "steam-web-api-key"])));
}

/// A keyring that doesn't come up in time: the keys config.toml says it holds that nothing else
/// has are said to be missing, with what Lodestar saw; the one kept in the private file isn't.
#[test]
fn a_keyring_that_never_comes_up_says_which_keys_it_did_not_give_back() {
    let Some(bus) = PrivateBus::start() else { return };
    let dir = tempfile::tempdir().unwrap();
    file::KeysFile::in_dir(dir.path()).put("romm-token", "TESTKEY-rmm").unwrap();
    // The waiting ends by the clock: what is asserted is what it says after.
    let k = keeper_on(&bus, dir.path(), &["steam-web-api-key", "romm-token"], Duration::from_millis(300));
    let r = next(&k);
    assert!(r.watching && r.missing.is_none(), "{r:?}");
    let r = next(&k);
    assert!(!r.watching && !r.loaded, "{r:?}");
    assert_eq!(r.missing, Some(Missing { names: names(&["steam-web-api-key"]), why: MissingWhy::NeverCame }));
    assert_eq!(r.place, Some(Place::File(dir.path().join("secrets.toml"))));
    assert!(r.notice.is_none(), "{r:?}");
    // Looked for again from Settings, without a wait: only that none is running.
    k.use_keyring();
    let r = next(&k);
    assert_eq!(r.missing, Some(Missing { names: names(&["steam-web-api-key"]), why: MissingWhy::NotThere }));
}

/// No waiting asked for (a command-line run): what is missing is said at once.
#[test]
fn without_waiting_a_missing_keyring_says_at_once() {
    let Some(bus) = PrivateBus::start() else { return };
    let dir = tempfile::tempdir().unwrap();
    let r = next(&keeper_on(&bus, dir.path(), &["steam-web-api-key"], Duration::ZERO));
    assert!(!r.watching && r.loaded, "{r:?}");
    assert_eq!(r.missing, Some(Missing { names: names(&["steam-web-api-key"]), why: MissingWhy::NotThere }));
    // A key the user cleared isn't asked for, though a copy may be in the keyring.
    let k = Keeper::start(Start {
        bus: Some(Bus::Address(bus.address.clone())),
        config_dir: dir.path().to_path_buf(),
        application: "lodestar".into(),
        from_config: BTreeMap::new(),
        recorded: names(&["steam-web-api-key", "romm-token"]),
        cleared: names(&["steam-web-api-key"]),
        dismissed: Default::default(),
        watch_for: Duration::ZERO,
        own_file: false,
        wake: Box::new(|| {}),
    });
    assert_eq!(next(&k).missing, Some(Missing { names: names(&["romm-token"]), why: MissingWhy::NotThere }));
}

/// The keyring answers but without a key config.toml says it holds: it is said to be missing, its
/// name stays recorded (it may still be in there), and nothing is written over or removed from
/// the keyring; typing it again stores it, and the notice goes.
#[test]
fn a_keyring_that_answers_without_a_recorded_key_keeps_its_name_and_its_items() {
    let shared = holding(&[("romm-token", "TESTKEY-rmm")]);
    let Some(mock) = Mock::start(shared) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&mock.bus, dir.path(), &["steam-web-api-key", "romm-token"], Duration::from_secs(60));
    let r = next(&k);
    assert_eq!(r.place, Some(Place::Keyring(None)));
    assert!(!r.watching, "a keyring that answers isn't waited for");
    assert_eq!(r.missing, Some(Missing { names: names(&["steam-web-api-key"]), why: MissingWhy::WithoutThem }));
    assert_eq!(r.in_keyring, Some(names(&["romm-token", "steam-web-api-key"])));
    // Saving the settings without it removes nothing.
    k.sync(map(&[("romm-token", "TESTKEY-rmm")]));
    let r = next(&k);
    assert!(r.problems.is_empty(), "{r:?}");
    assert_eq!(r.missing.map(|l| l.names), Some(names(&["steam-web-api-key"])));
    assert_eq!(mock.stored().keys().collect::<Vec<_>>(), ["romm-token"]);
    // Typed again: stored, and no longer missing.
    k.sync(map(&[("romm-token", "TESTKEY-rmm"), ("steam-web-api-key", "TESTKEY-new")]));
    let r = next(&k);
    assert_eq!(r.missing, None);
    assert_eq!(mock.stored()["steam-web-api-key"].1, "TESTKEY-new");
}

/// "Dismiss" stops asking for the keys: their names stay recorded, nothing in the keyring changes.
#[test]
fn dismissing_missing_keys_only_stops_asking_for_them() {
    let shared = holding(&[("romm-token", "TESTKEY-rmm")]);
    let Some(mock) = Mock::start(shared) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&mock.bus, dir.path(), &["steam-web-api-key", "romm-token"], Duration::ZERO);
    assert!(next(&k).missing.is_some());
    k.forget_missing(names(&["steam-web-api-key"]));
    let r = next(&k);
    assert_eq!(r.missing, None);
    assert_eq!(r.in_keyring, Some(names(&["romm-token", "steam-web-api-key"])), "still recorded");
    assert_eq!(mock.stored().keys().collect::<Vec<_>>(), ["romm-token"]);
}

/// The keyring's everyday name is remembered while it is in use, to name it when it is gone; one
/// without a known name in use now leaves none (it isn't the one used before), and so does one
/// that holds none of Lodestar's keys.
#[test]
fn the_keyrings_name_is_remembered_for_when_it_is_gone() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let wallet = Place::Keyring(Some("KDE Wallet".into()));
    assert!(!st.note_place(Some(&wallet), false), "no keys in it");
    assert_eq!(st.config.wallet_program, None);
    // The first key saved there: named with the report that says so.
    let first = map(&[("steam-web-api-key", "TESTKEY123")]);
    let in_keyring = Some(names(&["steam-web-api-key"]));
    st.secrets_report(Report { place: Some(wallet.clone()), holds: Some(first), in_keyring, ..Default::default() });
    assert_eq!(st.config.wallet_program.as_deref(), Some("kde"));
    st.config.wallet_program = None;
    assert!(st.note_place(Some(&wallet), false), "changed: to be saved");
    assert_eq!(st.config.wallet_program.as_deref(), Some("kde"));
    assert!(!st.note_place(Some(&wallet), false), "unchanged: nothing to save");
    assert!(!st.note_place(Some(&Place::File(tmp.path().join("secrets.toml"))), false));
    assert_eq!(st.config.wallet_program.as_deref(), Some("kde"));
    // One without a known name, not read yet or without the keys: the name stays …
    assert!(!st.note_place(Some(&Place::Keyring(None)), true));
    assert_eq!(st.config.wallet_program.as_deref(), Some("kde"));
    // … and holding them, it is the keyring in use, which Lodestar can't name.
    assert!(st.note_place(Some(&Place::Keyring(None)), false));
    assert_eq!(st.config.wallet_program, None);
    assert!(st.note_place(Some(&wallet), false));
    // Every key cleared: none left to miss.
    st.config.keys_in_keyring.clear();
    assert!(st.note_place(Some(&wallet), false));
    assert_eq!(st.config.wallet_program, None);
    st.config.keys_in_keyring = names(&["steam-web-api-key"]);
    assert!(st.note_place(Some(&wallet), false));
    // Another keyring program answering without the keys saved in this one: its name is kept.
    let other = Place::Keyring(Some("KeePassXC".into()));
    assert!(!st.note_place(Some(&other), true));
    assert_eq!(st.config.wallet_program.as_deref(), Some("kde"));
    assert!(st.note_place(Some(&other), false));
    assert_eq!(st.config.wallet_program.as_deref(), Some("keepassxc"));
}

/// Another keyring program than the one the keys were saved in answers, without them: the notice
/// says what Lodestar saw, without blaming the one running now.
#[test]
fn another_keyring_answering_without_the_keys_is_not_blamed() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.config.wallet_program = Some("gnome".into());
    st.config.keys_in_keyring = names(&["steam-web-api-key"]);
    st.secrets.place = Some(Place::Keyring(Some("KeePassXC".into())));
    st.secrets.missing = Some(Missing { names: names(&["steam-web-api-key"]), why: MissingWhy::WithoutThem });
    assert_eq!(
        st.keyring_missing_text().unwrap(),
        "Lodestar saved your Steam Web API key (Settings, Achievements) in GNOME Keyring, but the keyring running now \
         is KeePassXC, which doesn't have it. It may still be in GNOME Keyring. You can start GNOME Keyring instead, \
         or look for it there. If you choose to keep keys in Lodestar's own file instead, you'll need to type it again."
    );
    assert_eq!(
        st.keyring_missing_banner().unwrap(),
        "The keyring running now (KeePassXC) doesn't have keys Lodestar saved in GNOME Keyring. Settings, Metadata \
         says more"
    );
    // The same program as before: the keyring's own trouble, as always.
    st.config.wallet_program = Some("keepassxc".into());
    assert!(st.keyring_missing_text().unwrap().starts_with("Your desktop's keyring (KeePassXC) didn't give back"));
    assert!(st.keyring_missing_banner().unwrap().starts_with("Your desktop's keyring (KeePassXC) didn't give back"));
}

/// Lodestar's own key for sharing between PCs can't be typed by anyone, so no notice asks for it
/// (the page for sharing says it is missing), alone or among others.
#[test]
fn a_missing_sharing_key_is_never_asked_for() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let missing = |all: &[&str]| Some(Missing { names: names(all), why: MissingWhy::WithoutThem });
    st.secrets.missing = missing(&[SHARING_KEY]);
    assert_eq!((st.keyring_missing_text(), st.keyring_missing_banner()), (None, None));
    st.secrets.missing = missing(&[SHARING_KEY, "romm-token"]);
    assert!(!st.keyring_missing_text().unwrap().contains("sharing"));
}

/// A keyring Lodestar has no name for answers without keys saved in a named one: the notice
/// names the one they were saved in and says what Lodestar saw, without saying they were saved in
/// the one running now (nor that it is another program: that isn't known).
#[test]
fn an_unnamed_keyring_answering_without_the_keys_names_the_one_they_were_saved_in() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.config.wallet_program = Some("gnome".into());
    st.config.keys_in_keyring = names(&["steam-web-api-key"]);
    st.secrets.place = Some(Place::Keyring(None));
    st.secrets.missing = Some(Missing { names: names(&["steam-web-api-key"]), why: MissingWhy::WithoutThem });
    assert_eq!(
        st.keyring_missing_text().unwrap(),
        "Lodestar saved your Steam Web API key (Settings, Achievements) in GNOME Keyring. The keyring running now \
         responded, but without it. This is a problem with the keyring, not with Lodestar. It may still be in GNOME \
         Keyring: you can look for it in its own program. If you choose to keep keys in Lodestar's own file instead, \
         you'll need to type it again."
    );
    assert_eq!(
        st.keyring_missing_banner().unwrap(),
        "The keyring running now responded without keys Lodestar saved in GNOME Keyring. This is a problem with the \
         keyring, not with Lodestar: they may still be in GNOME Keyring. Settings, Metadata says more"
    );
    // With no name saved either, the keyring's own trouble, as always.
    st.config.wallet_program = None;
    assert!(st.keyring_missing_text().unwrap().starts_with("Your desktop's keyring didn't give back"));
    assert!(st.keyring_missing_banner().unwrap().starts_with("Your desktop's keyring didn't give back"));
}

/// The same through the keeper's reports: neither the one sent while another keyring program asks
/// to be unlocked (it wasn't read yet) nor its answer without the keys takes the saved name; an
/// answer with every key does.
#[test]
fn a_keyring_asking_to_be_unlocked_doesnt_take_the_saved_keyrings_name() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.config.wallet_program = Some("gnome".into());
    st.config.keys_in_keyring = names(&["steam-web-api-key"]);
    let keepassxc = || Some(Place::Keyring(Some("KeePassXC".into())));
    st.secrets_report(Report { place: keepassxc(), waiting: true, ..Default::default() });
    assert_eq!(st.config.wallet_program.as_deref(), Some("gnome"));
    let missing = Missing { names: names(&["steam-web-api-key"]), why: MissingWhy::WithoutThem };
    st.secrets_report(Report {
        place: keepassxc(),
        missing: Some(missing),
        holds: Some(map(&[])),
        ..Default::default()
    });
    assert_eq!(st.config.wallet_program.as_deref(), Some("gnome"));
    let text = st.keyring_missing_text().unwrap();
    assert!(text.contains("in GNOME Keyring, but the keyring running now is KeePassXC"), "{text}");
    // Typed again, the key is in KeePassXC now, and the keys are kept there.
    let typed = map(&[("steam-web-api-key", "TESTKEY-new")]);
    st.secrets_report(Report { place: keepassxc(), holds: Some(typed), ..Default::default() });
    assert_eq!(st.config.wallet_program.as_deref(), Some("keepassxc"));
}

/// Keys saved in a keyring Lodestar has no name for, then a named one answering without them:
/// the name stays unsaved, so a later start without a keyring doesn't say they were saved in the
/// named one.
#[test]
fn a_named_keyring_without_the_keys_isnt_saved_as_the_one_they_were_in() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.config.wallet_program = Some("gnome".into());
    st.config.keys_in_keyring = names(&["steam-web-api-key"]);
    st.secrets_report(Report {
        place: Some(Place::Keyring(None)),
        holds: Some(map(&[("steam-web-api-key", "TESTKEY123")])),
        in_keyring: Some(names(&["steam-web-api-key"])),
        ..Default::default()
    });
    assert_eq!(st.config.wallet_program, None);
    let missing = Missing { names: names(&["steam-web-api-key"]), why: MissingWhy::WithoutThem };
    st.secrets_report(Report {
        place: Some(Place::Keyring(Some("GNOME Keyring".into()))),
        missing: Some(missing),
        holds: Some(map(&[])),
        ..Default::default()
    });
    assert_eq!(st.config.wallet_program, None);
}

/// A key the keyring didn't give back, typed again after keeping keys in the file and then
/// cleared: a copy may still be in the keyring, so it is noted as cleared, and going back to the
/// keyring at a later start doesn't call it missing.
#[test]
fn a_missing_key_typed_and_cleared_in_the_file_is_not_missing_later() {
    let Some(mock) = Mock::start(holding(&[("steam-web-api-key", "TESTKEY123")])) else { return };
    let dir = tempfile::tempdir().unwrap();
    let both = ["steam-web-api-key", "igdb-client-id"];
    let k = keeper_on(&mock.bus, dir.path(), &both, Duration::ZERO);
    assert_eq!(next(&k).missing.map(|m| m.names), Some(names(&["igdb-client-id"])));
    k.keep_in_file();
    next(&k);
    let steam = ("steam-web-api-key", "TESTKEY123");
    k.sync(map(&[steam, ("igdb-client-id", "TESTKEY-igdb")]));
    next(&k);
    k.sync(map(&[steam]));
    let r = next(&k);
    assert!(r.problems.is_empty(), "{r:?}");
    assert_eq!(r.cleared, Some(names(&["igdb-client-id"])));
    drop(k);
    let k = Keeper::start(Start {
        bus: Some(mock.bus()),
        config_dir: dir.path().to_path_buf(),
        application: "lodestar".into(),
        from_config: BTreeMap::new(),
        recorded: names(&both),
        cleared: names(&["igdb-client-id"]),
        dismissed: Default::default(),
        watch_for: Duration::ZERO,
        own_file: false,
        wake: Box::new(|| {}),
    });
    next(&k);
    k.use_keyring();
    let r = next(&k);
    assert_eq!(r.place, Some(Place::Keyring(None)), "{r:?}");
    assert_eq!(r.missing, None, "{r:?}");
}

/// The keyring's copy of a cleared key is removed at start, and then storing a key from the keys
/// file fails in the same read: the record of the cleared key goes all the same, so the next
/// start doesn't call it missing.
#[test]
fn a_cleared_copy_removed_before_the_keyring_stops_answering_leaves_its_record() {
    let shared = Shared { create_fails: true, ..holding(&[("steam-web-api-key", "TESTKEY-old")]) };
    let Some(mock) = Mock::start(shared) else { return };
    let tmp = tempfile::tempdir().unwrap();
    let config_dir = tmp.path().join("config");
    crate::test_support::write_file(
        &config_dir.join("config.toml"),
        "keys_in_keyring = [\"steam-web-api-key\"]\nkeys_cleared = [\"steam-web-api-key\"]\n",
    );
    file::KeysFile::in_dir(&config_dir).put("romm-token", "TESTKEY-rmm").unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.config = Config::load(&st.paths);
    st.secrets.watch_for = Some(Duration::ZERO);
    st.start_secrets(Some(mock.bus()), false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.config.keys_cleared.is_empty()));
    assert!(mock.stored().is_empty(), "the cleared copy is gone");
    assert!(matches!(st.secrets.place, Some(Place::FileForNow { why: Fallback::Failed, .. })));
    assert!(st.config.keys_in_keyring.is_empty(), "{:?}", st.config.keys_in_keyring);
}

/// "Try the keyring again" after it stopped answering opens a new session with it, as a keyring
/// program started again knows nothing of the old one; the key kept meanwhile moves in.
#[test]
fn trying_a_keyring_that_stopped_answering_again_looks_for_it_anew() {
    let Some(mock) = Mock::start(Shared { create_fails: true, ..Default::default() }) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&mock.bus, dir.path(), &[], Duration::ZERO);
    next(&k);
    k.sync(map(&[("romm-token", "TESTKEY-rmm")]));
    let r = next(&k);
    assert!(matches!(r.place, Some(Place::FileForNow { why: Fallback::Failed, .. })), "{r:?}");
    let sessions = mock.state.lock().sessions;
    mock.state.lock().create_fails = false;
    k.use_keyring();
    let r = next(&k);
    assert_eq!(r.place, Some(Place::Keyring(None)), "{r:?}");
    assert_eq!(mock.state.lock().sessions, sessions + 1);
    assert_eq!(mock.stored().keys().collect::<Vec<_>>(), ["romm-token"]);
}

/// Keys kept in Lodestar's own file while its keys file can't be read: Settings now says keys
/// changed are used only until Lodestar closes, not that they go to the keyring.
#[test]
fn keeping_keys_in_a_file_that_cant_be_read_says_where_keys_go_now() {
    let Some(mock) = Mock::start(Shared::default()) else { return };
    let dir = tempfile::tempdir().unwrap();
    let keys = file::KeysFile::in_dir(dir.path());
    crate::test_support::write_file(&keys.path, "[keys]\nromm-token = \"x\n");
    let k = keeper_on(&mock.bus, dir.path(), &["steam-web-api-key"], Duration::ZERO);
    let r = next(&k);
    let [problem] = r.problems.as_slice() else { panic!("{r:?}") };
    assert!(problem.contains("line 2 of") && problem.contains("kept in your desktop's keyring"), "{problem}");
    k.keep_in_file();
    let r = next(&k);
    assert!(matches!(r.place, Some(Place::OwnFile(_))), "{r:?}");
    let [problem] = r.problems.as_slice() else { panic!("{r:?}") };
    assert!(problem.contains("line 2 of") && problem.ends_with("used only until Lodestar closes"), "{problem}");
}

/// "Try the keyring again" while a keyring that gave back its keys still doesn't respond: that
/// is said again, and the keys it gave back aren't called missing (which would hold it back).
#[test]
fn trying_again_a_keyring_that_still_doesnt_respond_says_so_again() {
    let Some(mock) = Mock::start(holding(&[("steam-web-api-key", "TESTKEY123")])) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&mock.bus, dir.path(), &["steam-web-api-key"], Duration::ZERO);
    assert_eq!(next(&k).missing, None);
    mock.state.lock().create_fails = true;
    k.sync(map(&[("steam-web-api-key", "TESTKEY123"), ("romm-token", "TESTKEY-rmm")]));
    let r = next(&k);
    assert!(matches!(r.place, Some(Place::FileForNow { why: Fallback::Failed, .. })), "{r:?}");
    assert!(r.notice.is_some(), "{r:?}");
    mock.state.lock().not_ready = true;
    k.use_keyring();
    let r = next(&k);
    assert!(matches!(r.place, Some(Place::FileForNow { why: Fallback::Failed, .. })), "{r:?}");
    assert_eq!(r.missing, None, "{r:?}");
    assert!(r.notice.is_some(), "said again: {r:?}");
}

/// Without a session bus to ask (none given, as for a test home, or none there at all) no keyring
/// was asked, so none is said not to have given keys back.
#[test]
fn without_a_bus_to_ask_no_keys_are_called_missing() {
    let dir = tempfile::tempdir().unwrap();
    for bus in [None, Some(nowhere_bus(dir.path()))] {
        let k = Keeper::start(Start {
            bus,
            config_dir: dir.path().to_path_buf(),
            application: "lodestar".into(),
            from_config: BTreeMap::new(),
            recorded: names(&["steam-web-api-key"]),
            cleared: Default::default(),
            dismissed: Default::default(),
            watch_for: Duration::ZERO,
            own_file: false,
            wake: Box::new(|| {}),
        });
        let r = next(&k);
        assert!(matches!(r.place, Some(Place::File(_))), "{r:?}");
        assert_eq!(r.missing, None, "{r:?}");
        assert!(r.no_bus, "{r:?}");
    }
    // Settings says so as when the desktop has no keyring, without offering to try one again.
    let tmp = tempfile::tempdir().unwrap();
    let mut st = app_on(tmp.path(), nowhere_bus(dir.path()), &["steam-web-api-key"], Duration::ZERO);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.secrets.ready));
    assert_eq!(
        st.keys_place_text(),
        ("Your desktop has no keyring, so the keys are kept in a private file only your account can read".into(), None)
    );
}

fn nowhere_bus(dir: &Path) -> Bus {
    Bus::Address(format!("unix:path={}", dir.join("no-bus").display()))
}

/// "Try the keyring again" while waiting for one that turns Lodestar away ends the wait: when it
/// still doesn't answer, that is said at once, with the keys it didn't give back.
#[test]
fn trying_the_keyring_again_while_waiting_ends_the_wait() {
    let Some(bus) = PrivateBus::listing_broken("org.freedesktop.secrets") else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&bus, dir.path(), &["steam-web-api-key"], Duration::from_secs(60));
    assert!(next(&k).watching);
    k.use_keyring();
    let r = next(&k);
    assert!(!r.watching, "{r:?}");
    assert_eq!(r.missing.map(|m| m.why), Some(MissingWhy::NoAnswer));
}

/// A keyring that doesn't answer: the keys it should hold are missing "no answer", said in place
/// of the plain "didn't respond" notice.
#[test]
fn a_keyring_that_does_not_answer_says_which_keys_it_holds() {
    let shared = Shared { hang_secrets: true, ..holding(&[("steam-web-api-key", "TESTKEY123")]) };
    let Some(mock) = Mock::start(shared) else { return };
    let dir = tempfile::tempdir().unwrap();
    let r = next(&keeper_on(&mock.bus, dir.path(), &["steam-web-api-key"], Duration::ZERO));
    assert_eq!(r.missing, Some(Missing { names: names(&["steam-web-api-key"]), why: MissingWhy::NoAnswer }));
    assert!(r.notice.is_none(), "{r:?}");
    assert_eq!(mock.stored()["steam-web-api-key"].1, "TESTKEY123");
}

/// Keys in another collection the user left locked aren't missing (their answer), and stay
/// recorded (they are still there); nor are the keys of a keyring the user left locked missing.
#[test]
fn keys_behind_a_lock_the_user_kept_are_not_missing() {
    let mut shared = Shared { old_locked: true, accept_unlock: false, ..Default::default() };
    shared.next = 1;
    shared.items.insert(1, item_in(OLD, "steam-web-api-key", "TESTKEY-old"));
    let Some(mock) = Mock::start(shared) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&mock.bus, dir.path(), &["steam-web-api-key"], Duration::ZERO);
    assert!(next(&k).waiting);
    let r = next(&k);
    assert_eq!(r.place, Some(Place::Keyring(None)));
    assert_eq!(r.missing, None, "{r:?}");
    assert_eq!(r.in_keyring, Some(names(&["steam-web-api-key"])));
    let shared = Shared { locked: true, accept_unlock: false, ..holding(&[("steam-web-api-key", "TESTKEY123")]) };
    let Some(mock) = Mock::start(shared) else { return };
    let k = keeper_on(&mock.bus, dir.path(), &["steam-web-api-key"], Duration::ZERO);
    assert!(next(&k).waiting);
    let r = next(&k);
    assert!(matches!(r.place, Some(Place::FileForNow { why: Fallback::Locked, .. })), "{r:?}");
    assert_eq!(r.missing, None, "{r:?}");
    // Nor those of a keyring never set up (Settings offers to set it up).
    let Some(mock) = Mock::start(Shared { no_default: true, ..Default::default() }) else { return };
    let r = next(&keeper_on(&mock.bus, dir.path(), &["steam-web-api-key"], Duration::ZERO));
    assert!(matches!(r.place, Some(Place::FileForNow { why: Fallback::NotSetUp, .. })), "{r:?}");
    assert_eq!(r.missing, None, "{r:?}");
}

/// No keyring came up: Settings names the keyring Lodestar used last, says it is the keyring's
/// trouble, not Lodestar's, and what Lodestar saw; the banner is shown once. A key typed again
/// leaves the notice; "Dismiss" stops asking for the rest, which stay recorded.
#[test]
fn settings_says_a_missing_keyring_did_not_give_keys_back() {
    let Some(bus) = PrivateBus::start() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.config.keys_in_keyring = names(&["steam-web-api-key", "igdb-client-id"]);
    st.config.wallet_program = Some("kde".into());
    st.secrets.watch_for = Some(Duration::ZERO);
    st.start_secrets(Some(Bus::Address(bus.address.clone())), false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.keyring_missing_text().is_some()));
    assert_eq!(
        st.keyring_missing_text().unwrap(),
        "Your desktop's keyring (KDE Wallet) didn't give back your IGDB client ID (Settings, Metadata) and your \
         Steam Web API key (Settings, Achievements), which Lodestar saved there. This is a problem with the keyring, \
         not with Lodestar. They may still be in the keyring. No keyring was running when Lodestar looked for it. You \
         can check that the keyring program is running and is set to start when you log in. If you choose to keep \
         keys in Lodestar's own file instead, you'll need to type them again."
    );
    let (text, button) = st.keys_place_text();
    assert!(text.starts_with("Your desktop's keyring isn't running"), "{text}");
    assert_eq!(button, None, "the notice has its own buttons");
    let banner = "Your desktop's keyring (KDE Wallet) didn't give back keys Lodestar saved there. This is a problem \
                  with the keyring, not with Lodestar: the keys may still be in it. Settings, Metadata says more";
    assert_eq!(st.toasts.iter().filter(|t| t.text == banner).count(), 1);
    // Typed again: no longer asked for. Saving reports again; the banner isn't shown again.
    st.config.achievements.steam_web_api_key = Some("TESTKEY-new".into());
    // Not asked for from the moment it's typed, before the keeper has it.
    let text = st.keyring_missing_text().unwrap();
    assert!(!text.contains("Steam Web API key"), "{text}");
    st.save_config();
    let answered = |st: &crate::app::AppState| st.secrets.held.contains_key("steam-web-api-key");
    assert!(st.poll_until(Duration::from_secs(20), answered));
    let text = st.keyring_missing_text().unwrap();
    assert!(
        text.contains("didn't give back your IGDB client ID (Settings, Metadata), which")
            && text.contains(". It may still be in the keyring."),
        "{text}"
    );
    assert_eq!(toasts_with(&st, "didn't give back"), 1);
    // Dismissed: the key it shows isn't asked for again (config.toml says so), and stays
    // recorded, as a copy may still be in the keyring. Nothing else changes.
    st.dismiss_keyring_missing();
    assert_eq!(st.config.keys_dismissed, names(&["igdb-client-id"]));
    assert_eq!(st.config.keys_in_keyring, names(&["igdb-client-id", "steam-web-api-key"]));
    // The keeper's answer (in order, before the one to this save) says nothing more is missing.
    st.config.achievements.steam_web_api_key = Some("TESTKEY-newer".into());
    st.save_config();
    let answered = |st: &crate::app::AppState| {
        st.secrets.held.get("steam-web-api-key").map(String::as_str) == Some("TESTKEY-newer")
    };
    assert!(st.poll_until(Duration::from_secs(20), answered));
    assert_eq!(st.secrets.missing, None);
    assert_eq!(st.keyring_missing_text(), None);
    assert_eq!(toasts_with(&st, "didn't give back"), 1);
    let saved = std::fs::read_to_string(st.paths.config_file()).unwrap();
    assert!(
        saved.contains("keys_dismissed = [\"igdb-client-id\"]") && saved.contains("wallet_program = \"kde\""),
        "{saved}"
    );
}

/// The other two things Lodestar may see, each in its own words.
#[test]
fn settings_says_what_the_keyring_did_when_it_answered() {
    let tmp = tempfile::tempdir().unwrap();
    // Answered without the key; it has no name Lodestar knows, so it isn't called by the name
    // of the one used last (it may be another): where the key was saved is said apart.
    let Some(mock) = Mock::start(Shared::default()) else { return };
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.config.keys_in_keyring = names(&["steam-web-api-key"]);
    st.config.wallet_program = Some("kde".into());
    st.start_secrets(Some(mock.bus()), false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.keyring_missing_text().is_some()));
    assert_eq!(
        st.keyring_missing_text().unwrap(),
        "Lodestar saved your Steam Web API key (Settings, Achievements) in KDE Wallet. The keyring running now \
         responded, but without it. This is a problem with the keyring, not with Lodestar. It may still be in KDE \
         Wallet: you can look for it in its own program. If you choose to keep keys in Lodestar's own file instead, \
         you'll need to type it again."
    );
    assert_eq!(st.keys_place_text(), ("Kept in your desktop's keyring".into(), None));
    // Didn't answer.
    let shared =
        Shared { hang_secrets: true, ..holding(&[("steam-web-api-key", "TESTKEY123"), ("romm-token", "TESTKEY-rmm")]) };
    let Some(mock) = Mock::start(shared) else { return };
    let tmp = tempfile::tempdir().unwrap();
    let mut st = app_on(tmp.path(), mock.bus(), &["steam-web-api-key", "romm-token"], Duration::ZERO);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.keyring_missing_text().is_some()));
    let text = st.keyring_missing_text().unwrap();
    assert!(
        text.contains(
            "The keyring didn't respond when Lodestar asked for them. You can check that the keyring program is \
             running"
        ) && text
            .ends_with("If you choose to keep keys in Lodestar's own file instead, you'll need to type them again."),
        "{text}"
    );
    assert_eq!(toasts_with(&st, "didn't respond"), 0, "the notice says it, not a second toast");
}

/// "Keep keys in Lodestar's own file": what the keyring gave back is copied to the file, the
/// keyring's copies stay, a cleared key's copy is kept out of use, and a start with the choice
/// made doesn't open the keyring. "Use the desktop's keyring" moves them back in.
#[test]
fn keeping_keys_in_the_file_copies_them_and_leaves_the_keyring_alone() {
    let shared = holding(&[("steam-web-api-key", "TESTKEY123"), ("romm-token", "TESTKEY-rmm")]);
    let Some(mock) = Mock::start(shared) else { return };
    let dir = tempfile::tempdir().unwrap();
    let keys = file::KeysFile::in_dir(dir.path());
    let k = keeper_on(&mock.bus, dir.path(), &["steam-web-api-key", "romm-token", "igdb-client-id"], Duration::ZERO);
    assert!(next(&k).missing.is_some());
    k.keep_in_file();
    let r = next(&k);
    assert_eq!(r.place, Some(Place::OwnFile(keys.path.clone())));
    assert_eq!(r.missing, None, "{r:?}");
    assert_eq!(r.in_keyring, None, "the record of the keyring's keys is kept");
    let both = map(&[("romm-token", "TESTKEY-rmm"), ("steam-web-api-key", "TESTKEY123")]);
    assert_eq!(keys.read_all().unwrap(), both);
    assert_eq!(mock.stored().len(), 2);
    // Cleared: gone from the file; the keyring's copy stays, out of use.
    k.sync(map(&[("steam-web-api-key", "TESTKEY123")]));
    let r = next(&k);
    assert_eq!(r.place, Some(Place::OwnFile(keys.path.clone())), "{r:?}");
    assert!(r.problems.is_empty(), "nothing went wrong: {r:?}");
    assert!(r.cleared.unwrap().contains("romm-token"));
    assert_eq!(keys.read_all().unwrap(), map(&[("steam-web-api-key", "TESTKEY123")]));
    assert_eq!(mock.stored().len(), 2);
    drop(k);
    // The next start, with the choice made: the file, and the keyring isn't opened.
    let sessions = mock.state.lock().sessions;
    let k = Keeper::start(Start {
        bus: Some(mock.bus()),
        config_dir: dir.path().to_path_buf(),
        application: "lodestar".into(),
        from_config: map(&[("thegamesdb-key", "TESTKEY-tgdb")]),
        recorded: names(&["steam-web-api-key", "romm-token"]),
        cleared: names(&["romm-token"]),
        dismissed: Default::default(),
        watch_for: Duration::from_secs(60),
        own_file: true,
        wake: Box::new(|| {}),
    });
    let r = next(&k);
    assert_eq!(r.place, Some(Place::OwnFile(keys.path.clone())));
    assert!(!r.watching && r.missing.is_none() && r.problems.is_empty(), "{r:?}");
    assert_eq!(r.moved, ["thegamesdb-key"]);
    assert_eq!(mock.stored().len(), 2);
    assert_eq!(mock.state.lock().sessions, sessions, "the keyring isn't opened");
    // Back to the keyring: the file's keys move in, the cleared copy goes.
    k.use_keyring();
    let r = next(&k);
    assert_eq!(r.place, Some(Place::Keyring(None)));
    assert_eq!(
        mock.stored().into_iter().map(|(n, (_, v))| (n, v)).collect::<BTreeMap<_, _>>(),
        map(&[("steam-web-api-key", "TESTKEY123"), ("thegamesdb-key", "TESTKEY-tgdb")])
    );
    assert!(!keys.exists());
}

/// The choice to keep keys in the file outlasts a config.toml that lost it (one that couldn't be
/// read gives the defaults): the next start keeps them in the file and doesn't open the keyring,
/// until the user goes back to it.
#[test]
fn the_choice_to_keep_keys_in_the_file_outlasts_a_config_that_lost_it() {
    let Some(mock) = Mock::start(holding(&[("steam-web-api-key", "TESTKEY123")])) else { return };
    let dir = tempfile::tempdir().unwrap();
    let keys = file::KeysFile::in_dir(dir.path());
    let k = keeper_on(&mock.bus, dir.path(), &["steam-web-api-key", "igdb-client-id"], Duration::ZERO);
    next(&k);
    k.keep_in_file();
    assert_eq!(next(&k).place, Some(Place::OwnFile(keys.path.clone())));
    drop(k);
    let sessions = mock.state.lock().sessions;
    let k = keeper_on(&mock.bus, dir.path(), &[], Duration::ZERO);
    let r = next(&k);
    assert_eq!(r.place, Some(Place::OwnFile(keys.path.clone())), "{r:?}");
    assert_eq!(mock.state.lock().sessions, sessions, "the keyring isn't opened");
    assert_eq!(keys.read_all().unwrap(), map(&[("steam-web-api-key", "TESTKEY123")]));
    k.use_keyring();
    assert_eq!(next(&k).place, Some(Place::Keyring(None)));
    drop(k);
    let k = keeper_on(&mock.bus, dir.path(), &[], Duration::ZERO);
    assert_eq!(next(&k).place, Some(Place::Keyring(None)), "gone back to the keyring");
}

/// A keys file that can't take the keys: the choice isn't made, and the keyring stays in use.
#[test]
fn keeping_keys_in_a_file_that_cannot_take_them_keeps_the_keyring() {
    let shared = holding(&[("steam-web-api-key", "TESTKEY123")]);
    let Some(mock) = Mock::start(shared) else { return };
    let dir = tempfile::tempdir().unwrap();
    let keys = file::KeysFile::in_dir(dir.path());
    let k = keeper_on(&mock.bus, dir.path(), &[], Duration::ZERO);
    next(&k);
    std::fs::write(&keys.path, "[keys]\nromm-token = \"x\n").unwrap();
    k.keep_in_file();
    let r = next(&k);
    assert_eq!(r.place, Some(Place::Keyring(None)));
    let [problem] = r.problems.as_slice() else { panic!("{r:?}") };
    assert!(problem.contains("keeps using the keyring"), "{problem}");
    // And it stays so: the next report (asked for here) still has the keyring.
    k.forget_missing(std::collections::BTreeSet::new());
    assert_eq!(next(&k).place, Some(Place::Keyring(None)));
    // The file mended, keeping keys there works, and the failed try isn't said any more.
    std::fs::remove_file(&keys.path).unwrap();
    k.keep_in_file();
    let r = next(&k);
    assert_eq!(r.place, Some(Place::OwnFile(keys.path.clone())), "{r:?}");
    assert!(r.problems.is_empty(), "{r:?}");
    // Without a keyring the keys are in the file already: nothing is copied (a folder that
    // can't be written to doesn't stop the choice), and nothing is said of a keyring.
    use std::os::unix::fs::PermissionsExt;
    let Some(bus) = PrivateBus::start() else { return };
    let dir = tempfile::tempdir().unwrap();
    let keys = file::KeysFile::in_dir(dir.path());
    keys.put("romm-token", "TESTKEY-rmm").unwrap();
    let k = keeper_on(&bus, dir.path(), &["steam-web-api-key"], Duration::ZERO);
    next(&k);
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
    k.keep_in_file();
    let r = next(&k);
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(r.place, Some(Place::OwnFile(keys.path.clone())), "{r:?}");
    assert!(r.problems.is_empty(), "{r:?}");
}

/// A keyring that stopped answering after it gave keys back: "Keep keys in Lodestar's own file"
/// still copies what it gave (they are in no other place Lodestar reads), next to what the file
/// took meanwhile.
#[test]
fn keeping_keys_after_the_keyring_stopped_answering_copies_what_it_gave() {
    let Some(mock) = Mock::start(holding(&[("steam-web-api-key", "TESTKEY123")])) else { return };
    let dir = tempfile::tempdir().unwrap();
    let keys = file::KeysFile::in_dir(dir.path());
    let k = keeper_on(&mock.bus, dir.path(), &["steam-web-api-key", "igdb-client-id"], Duration::ZERO);
    assert!(next(&k).missing.is_some());
    mock.state.lock().create_fails = true;
    k.sync(map(&[("steam-web-api-key", "TESTKEY123"), ("romm-token", "TESTKEY-rmm")]));
    let r = next(&k);
    assert!(matches!(r.place, Some(Place::FileForNow { .. })), "{r:?}");
    assert_eq!(r.missing.map(|m| m.why), Some(MissingWhy::WithoutThem), "it answered without it");
    // A keys file that can't take them: nothing changes, and the keyring isn't said to be used.
    let kept = std::fs::read(&keys.path).unwrap();
    std::fs::write(&keys.path, "[keys]\nromm-token = \"x\n").unwrap();
    k.keep_in_file();
    let r = next(&k);
    assert!(matches!(r.place, Some(Place::FileForNow { .. })), "{r:?}");
    let [problem] = r.problems.as_slice() else { panic!("{r:?}") };
    assert!(problem.ends_with("so nothing changed"), "{problem}");
    std::fs::write(&keys.path, kept).unwrap();
    k.keep_in_file();
    let r = next(&k);
    assert_eq!(r.place, Some(Place::OwnFile(keys.path.clone())), "{r:?}");
    assert!(r.problems.is_empty(), "{r:?}");
    assert_eq!(keys.read_all().unwrap(), map(&[("romm-token", "TESTKEY-rmm"), ("steam-web-api-key", "TESTKEY123")]));
}

/// "Keep keys in Lodestar's own file" through the app: the choice is saved once the keys are in
/// the file, Settings says so and offers the keyring back, and a restart keeps it.
#[test]
fn the_choice_to_keep_keys_in_the_file_is_saved_and_can_be_undone() {
    let shared = holding(&[("romm-token", "TESTKEY-rmm")]);
    let Some(mock) = Mock::start(shared) else { return };
    let tmp = tempfile::tempdir().unwrap();
    let mut st = app_on(tmp.path(), mock.bus(), &["steam-web-api-key", "romm-token"], Duration::ZERO);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.keyring_missing_text().is_some()));
    st.keep_keys_in_file();
    assert!(st.poll_until(Duration::from_secs(20), |st| st.config.private_file_only));
    assert_eq!(st.keyring_missing_text(), None);
    assert_eq!(
        st.keys_place_text(),
        (
            "Kept in Lodestar's own private file, as you chose. Only your account can read it".into(),
            Some("Use the desktop's keyring")
        )
    );
    let config = st.paths.config_file();
    assert!(std::fs::read_to_string(&config).unwrap().contains("private_file_only = true"));
    assert_eq!(st.config.keys_in_keyring, names(&["steam-web-api-key", "romm-token"]), "the record is kept");
    st.finish_secrets();
    // A restart keeps the choice; the button takes the keyring back.
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.config = Config::load_file(&config);
    st.start_secrets(Some(mock.bus()), false);
    let rmm = |st: &crate::app::AppState| st.config.romm.token.as_deref() == Some("TESTKEY-rmm");
    assert!(st.poll_until(Duration::from_secs(20), rmm));
    assert!(st.keys_place_text().0.starts_with("Kept in Lodestar's own private file"));
    st.use_keyring();
    assert!(st.poll_until(Duration::from_secs(20), |st| !st.config.private_file_only));
    assert_eq!(st.keys_place_text().0, "Kept in your desktop's keyring");
    assert!(!std::fs::read_to_string(&config).unwrap().contains("private_file_only"));
}

/// Clearing a key a working keyring holds: it leaves the keyring and the record, and nothing
/// says the keyring lost it.
#[test]
fn clearing_a_key_from_a_working_keyring_is_not_called_missing() {
    let shared = holding(&[("steam-web-api-key", "TESTKEY123"), ("romm-token", "TESTKEY-rmm")]);
    let Some(mock) = Mock::start(shared) else { return };
    let tmp = tempfile::tempdir().unwrap();
    let mut st = app_on(tmp.path(), mock.bus(), &["steam-web-api-key", "romm-token"], Duration::ZERO);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.config.achievements.steam_web_api_key.is_some()));
    st.config.achievements.steam_web_api_key = None;
    st.save_config();
    let forgotten = |st: &crate::app::AppState| !st.config.keys_in_keyring.contains("steam-web-api-key");
    assert!(st.poll_until(Duration::from_secs(20), forgotten), "{:?}", st.config.keys_in_keyring);
    assert_eq!(mock.stored().keys().collect::<Vec<_>>(), ["romm-token"]);
    assert_eq!(st.keyring_missing_text(), None);
    assert_eq!(toasts_with(&st, "didn't give back"), 0);
}

/// A keyring that asks to be unlocked at start: nothing is said missing while its dialog is open
/// (no banner either), and once unlocked its keys are read.
#[test]
fn a_keyring_asking_to_be_unlocked_is_not_said_to_have_lost_keys() {
    let shared = Shared { locked: true, accept_unlock: true, ..holding(&[("steam-web-api-key", "TESTKEY123")]) };
    let Some(mock) = Mock::start(shared) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&mock.bus, dir.path(), &["steam-web-api-key"], Duration::ZERO);
    let r = next(&k);
    assert!(r.waiting && r.missing.is_none(), "{r:?}");
    let r = next(&k);
    assert!(r.loaded && r.missing.is_none(), "{r:?}");
    assert_eq!(r.holds.unwrap(), map(&[("steam-web-api-key", "TESTKEY123")]));
    // Through the app: no banner while asking.
    let shared = Shared { locked: true, accept_unlock: true, ..holding(&[("steam-web-api-key", "TESTKEY123")]) };
    let Some(mock) = Mock::start(shared) else { return };
    let tmp = tempfile::tempdir().unwrap();
    let mut st = app_on(tmp.path(), mock.bus(), &["steam-web-api-key"], Duration::ZERO);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.config.achievements.steam_web_api_key.is_some()));
    assert_eq!(toasts_with(&st, "didn't give back"), 0);
}

/// A keys file Lodestar can't read, on a desktop with no keyring: when the wait for one runs out
/// (a report of the wait alone), the problem still stands.
#[test]
fn the_wait_running_out_keeps_the_keys_file_problem() {
    let Some(bus) = PrivateBus::start() else { return };
    let dir = tempfile::tempdir().unwrap();
    let keys = file::KeysFile::in_dir(dir.path());
    std::fs::write(&keys.path, "[keys]\nromm-token = \"x\n").unwrap();
    let k = keeper_on(&bus, dir.path(), &[], Duration::from_millis(300));
    let r = next(&k);
    assert!(r.watching && !r.problems.is_empty(), "{r:?}");
    let first = r.problems;
    let r = next(&k);
    assert!(!r.watching, "{r:?}");
    assert_eq!(r.problems, first);
    // Keeping keys in the file from now on doesn't mend it.
    k.keep_in_file();
    let r = next(&k);
    assert_eq!(r.place, Some(Place::OwnFile(keys.path.clone())), "{r:?}");
    assert_eq!(r.problems, first);
}

/// A keyring that locks later in the session: while it asks to be unlocked (and after the user
/// declines), the names it didn't give back stay in the record config.toml keeps.
#[test]
fn a_keyring_asking_to_be_unlocked_later_keeps_the_names_it_didnt_give_back() {
    let Some(mock) = Mock::start(holding(&[("romm-token", "TESTKEY-rmm")])) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&mock.bus, dir.path(), &["steam-web-api-key", "romm-token"], Duration::ZERO);
    let both = names(&["romm-token", "steam-web-api-key"]);
    let r = next(&k);
    assert!(r.missing.is_some(), "{r:?}");
    assert_eq!(r.in_keyring.as_ref(), Some(&both));
    mock.state.lock().locked = true;
    k.sync(map(&[("romm-token", "TESTKEY-rmm"), ("thegamesdb-key", "TESTKEY-tgdb")]));
    let r = next(&k);
    assert!(r.waiting && r.missing.is_none(), "{r:?}");
    assert_eq!(r.in_keyring.as_ref(), Some(&both), "{r:?}");
}

/// Settings saved before the app took the keeper's last read (here: while the keyring was read
/// again) lack the keys it found: they remove none of them, and a key typed with them is kept.
#[test]
fn settings_saved_before_the_last_read_remove_no_key() {
    let Some(mock) = Mock::start(holding(&[("steam-web-api-key", "TESTKEY123")])) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&mock.bus, dir.path(), &["steam-web-api-key"], Duration::ZERO);
    assert!(next(&k).loaded);
    k.use_keyring();
    k.sync(map(&[("romm-token", "TESTKEY-rmm")]));
    assert!(next(&k).loaded);
    let r = next(&k);
    assert_eq!(r.holds.unwrap(), map(&[("romm-token", "TESTKEY-rmm"), ("steam-web-api-key", "TESTKEY123")]));
    assert!(mock.stored().contains_key("steam-web-api-key"));
    // Sent after taking it, clearing a key removes it.
    k.sync(map(&[("romm-token", "TESTKEY-rmm")]));
    assert_eq!(next(&k).holds.unwrap(), map(&[("romm-token", "TESTKEY-rmm")]));
    assert!(!mock.stored().contains_key("steam-web-api-key"));
}

/// Controller mode has no Settings page for keys: its banner says where to look, in desktop mode.
#[test]
fn the_banner_in_controller_mode_points_to_desktop_mode() {
    let Some(bus) = PrivateBus::start() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.mode = crate::app::Mode::Controller;
    st.config.keys_in_keyring = names(&["steam-web-api-key"]);
    st.secrets.watch_for = Some(Duration::ZERO);
    st.start_secrets(Some(Bus::Address(bus.address.clone())), false);
    let shown = |st: &crate::app::AppState| toasts_with(st, "didn't give back") == 1;
    assert!(st.poll_until(Duration::from_secs(20), shown));
    assert_eq!(toasts_with(&st, "the keys may still be in it. In desktop mode, Settings, Metadata says more"), 1);
}

/// A keyring that has its name but never answers is set aside for the run, as one that stops
/// answering always was: it isn't waited for, so it holds the start up once only.
#[test]
fn a_keyring_that_hangs_is_not_waited_for() {
    let Some(mock) = Mock::start(Shared { hang_sessions: true, ..Default::default() }) else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&mock.bus, dir.path(), &["steam-web-api-key"], Duration::from_secs(60));
    let r = next(&k);
    assert!(!r.watching, "{r:?}");
    assert!(matches!(r.place, Some(Place::FileForNow { why: Fallback::Failed, .. })), "{r:?}");
    assert_eq!(r.missing.map(|m| m.why), Some(MissingWhy::NoAnswer));
}

/// A keyring that comes up during the wait but never answers is set aside too: said once, after
/// one call's time limit, and not asked again for the rest of the wait.
#[test]
fn a_keyring_that_comes_up_and_hangs_is_set_aside() {
    let Some(bus) = PrivateBus::start() else { return };
    let dir = tempfile::tempdir().unwrap();
    let k = keeper_on(&bus, dir.path(), &["steam-web-api-key"], Duration::from_secs(60));
    assert!(next(&k).watching);
    let mock = Mock::serve(bus, Shared { hang_sessions: true, ..Default::default() });
    let r = next(&k);
    assert!(!r.watching, "{r:?}");
    assert!(matches!(r.place, Some(Place::FileForNow { why: Fallback::Failed, .. })), "{r:?}");
    assert_eq!(r.missing.map(|m| m.why), Some(MissingWhy::NoAnswer));
    assert!(k.wait(Duration::from_secs(3)).is_none(), "nothing more");
    assert_eq!(mock.state.lock().hung, 1, "asked once");
}

/// Dismiss right after a key the notice names was typed again, before the secrets thread
/// answered the save: the key typed stays recorded (a copy of it may still be in the keyring).
#[test]
fn dismiss_before_the_answer_to_a_typed_key_keeps_it_recorded() {
    let Some(bus) = PrivateBus::start() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let mut st =
        app_on(tmp.path(), Bus::Address(bus.address.clone()), &["steam-web-api-key", "igdb-client-id"], Duration::ZERO);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.keyring_missing_text().is_some()));
    st.config.achievements.steam_web_api_key = Some("TESTKEY-new".into());
    st.dismiss_keyring_missing();
    assert_eq!(st.config.keys_dismissed, names(&["igdb-client-id"]));
    assert_eq!(st.config.keys_in_keyring, names(&["igdb-client-id", "steam-web-api-key"]));
}

/// Dismissed, then typed again and cleared while no keyring runs: the user removed the key, so
/// the keyring's old copy doesn't come back at the next start where it runs; it is removed.
#[test]
fn a_dismissed_key_typed_and_cleared_doesnt_come_back_from_the_keyring() {
    let Some(bus) = PrivateBus::start() else { return };
    let tmp = tempfile::tempdir().unwrap();
    crate::test_support::write_file(
        &tmp.path().join("config").join("config.toml"),
        "keys_in_keyring = [\"steam-web-api-key\"]\n",
    );
    let wait = Duration::from_secs(20);
    let start = |bus: Bus| {
        let mut st = crate::app::AppState::for_test(tmp.path());
        st.config = Config::load(&st.paths);
        st.secrets.watch_for = Some(Duration::ZERO);
        st.start_secrets(Some(bus), false);
        st
    };
    let mut st = start(Bus::Address(bus.address.clone()));
    assert!(st.poll_until(wait, |st| st.keyring_missing_text().is_some()));
    st.dismiss_keyring_missing();
    st.config.achievements.steam_web_api_key = Some("TESTKEY-new".into());
    st.save_config();
    assert!(st.poll_until(wait, |st| st.secrets.held.contains_key("steam-web-api-key")));
    assert!(st.config.keys_dismissed.is_empty(), "back in use: asked for again if it goes missing");
    st.config.achievements.steam_web_api_key = None;
    st.save_config();
    assert!(st.poll_until(wait, |st| st.config.keys_cleared.contains("steam-web-api-key")));
    st.finish_secrets();
    drop(st);
    let mock = Mock::serve(bus, holding(&[("steam-web-api-key", "TESTKEY-old")]));
    let mut st = start(mock.bus());
    assert!(st.poll_until(wait, |st| st.config.keys_cleared.is_empty()), "the start removed the copy");
    assert_eq!(st.config.achievements.steam_web_api_key, None, "the old copy came back");
    assert!(mock.stored().is_empty());
    assert_eq!(st.keyring_missing_text(), None);
}

/// The same with the keyring running all along: the key typed again goes into it, and clearing it
/// removes that copy and its record, so the next start doesn't call it missing.
#[test]
fn a_dismissed_key_typed_and_cleared_with_the_keyring_running_isnt_missing_later() {
    let Some(mock) = Mock::start(Shared::default()) else { return };
    let tmp = tempfile::tempdir().unwrap();
    crate::test_support::write_file(
        &tmp.path().join("config").join("config.toml"),
        "keys_in_keyring = [\"steam-web-api-key\"]\n",
    );
    let wait = Duration::from_secs(20);
    let start = |mock: &Mock| {
        let mut st = crate::app::AppState::for_test(tmp.path());
        st.config = Config::load(&st.paths);
        st.secrets.watch_for = Some(Duration::ZERO);
        st.start_secrets(Some(mock.bus()), false);
        st
    };
    let mut st = start(&mock);
    assert!(st.poll_until(wait, |st| st.keyring_missing_text().is_some()));
    st.dismiss_keyring_missing();
    st.config.achievements.steam_web_api_key = Some("TESTKEY-new".into());
    st.save_config();
    assert!(st.poll_until(wait, |_| !mock.stored().is_empty()));
    st.config.achievements.steam_web_api_key = None;
    st.save_config();
    assert!(st.poll_until(wait, |st| mock.stored().is_empty() && st.config.keys_in_keyring.is_empty()));
    st.finish_secrets();
    drop(st);
    let mut st = start(&mock);
    assert!(st.poll_until(wait, |st| st.secrets.ready));
    assert_eq!(st.keyring_missing_text(), None);
}

/// A desktop with no keyring, for a user who never kept keys in one: Lodestar waits for one all
/// the same (keys added later would go in), but Settings says plainly there is none, not that
/// it waits.
#[test]
fn without_a_keyring_used_before_settings_doesnt_say_it_waits() {
    let Some(bus) = PrivateBus::start() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let mut st = app_on(tmp.path(), Bus::Address(bus.address.clone()), &[], Duration::from_secs(60));
    assert!(st.poll_until(Duration::from_secs(20), |st| st.secrets.ready));
    let (text, _) = st.keys_place_text();
    assert!(text.starts_with("Your desktop has no keyring"), "{text}");
    assert_eq!(st.keyring_missing_text(), None);
}

/// The tester's login: the read of the keys file at start and the read of the keyring that came
/// up a moment later both wait for the app's first look. Filling the settings from the first
/// sends a save without the keyring's keys: the keyring loses none of them, not even for a
/// moment, and the second read fills them in.
#[test]
fn two_reads_waiting_together_remove_nothing_from_the_keyring() {
    let Some(bus) = PrivateBus::start() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.config.keys_in_keyring = names(&["steam-web-api-key"]);
    st.secrets.watch_for = Some(Duration::from_secs(60));
    st.start_secrets(Some(Bus::Address(bus.address.clone())), false);
    let t0 = Instant::now();
    let reports = |n: usize| {
        while st.secrets_reports_waiting() < n {
            assert!(t0.elapsed() < Duration::from_secs(20), "{n} reports come");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    // The read of the keys file, sent once the thread found no keyring and watches for one.
    reports(1);
    let mock = Mock::serve(bus, holding(&[("steam-web-api-key", "TESTKEY123")]));
    reports(2);
    st.poll_secrets();
    assert_eq!(st.config.achievements.steam_web_api_key.as_deref(), Some("TESTKEY123"));
    // What the thread was handed is done when it ends.
    st.finish_secrets();
    assert_eq!(mock.state.lock().deletes, 0);
    assert!(mock.stored().contains_key("steam-web-api-key"));
}
