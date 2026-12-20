//! The desktop's keyring through the freedesktop Secret Service API (`org.freedesktop.secrets` on
//! the session bus), which KDE Wallet (Plasma 6) and GNOME Keyring both provide.
//!
//! Lodestar stores its items in the default collection with the attributes
//! `{application: "lodestar", name: <secret name>}`. It finds them in any collection (the user
//! may have picked another default since), and moves those found elsewhere into the default. The
//! session uses the "plain" algorithm: the value travels only over the local session bus, and
//! the keyring stores it encrypted.
//!
//! Every call here blocks (an unlock waits for the user's answer), so only the secrets worker
//! thread uses this.

use anyhow::{Context, Result, anyhow, bail};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;
use zbus::blocking::{Connection, Proxy};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

const BUS_NAME: &str = "org.freedesktop.secrets";
const SERVICE_PATH: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const ITEM: &str = "org.freedesktop.Secret.Item";
const PROMPT: &str = "org.freedesktop.Secret.Prompt";
/// A keyring that doesn't answer at all must not hold up Lodestar for long. Prompts aren't
/// bounded by this: waiting for the user's answer is a signal, not a method reply. The first call
/// that runs out of time puts the keyring aside for the run (worker.rs), so a start waits for
/// this once at most.
#[cfg(not(test))]
pub(super) const CALL_TIMEOUT: Duration = Duration::from_secs(8);
/// The stand-in keyring answers at once; one that hangs on purpose holds a test up only briefly.
#[cfg(test)]
pub(super) const CALL_TIMEOUT: Duration = Duration::from_secs(3);

/// A secret as the API passes it: (session, parameters, value, content type).
type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

/// Which bus to look for the keyring on.
#[derive(Clone, Debug)]
pub enum Bus {
    /// The desktop session's bus (`DBUS_SESSION_BUS_ADDRESS`).
    Session,
    /// A bus of its own (tests, with a stand-in keyring).
    #[cfg_attr(not(test), allow(dead_code))]
    Address(String),
}

/// What a prompt (unlocking the keyring) ended with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Done,
    Declined,
}

/// What removing a key ended with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removed {
    /// Every copy is gone.
    All,
    /// The keyring asked the user about removing the default collection's copy, who said no.
    Declined,
    /// The default collection's copy is gone, but another stays: the user left the collection
    /// it is in locked, or said no to removing it.
    CopyLeft,
}

pub struct Keyring {
    conn: Connection,
    session: OwnedObjectPath,
    /// The default collection (None: the keyring has none yet, see `set_up`).
    collection: Option<OwnedObjectPath>,
    /// The `application` attribute of Lodestar's items.
    application: String,
    /// "KDE Wallet", "GNOME Keyring" … (None: a keyring Lodestar doesn't know by name).
    pub provider: Option<String>,
}

/// Connect to `bus`. Ok(None) when nothing there provides a keyring (no Secret Service running
/// and none that the bus can start).
pub fn connect(bus: &Bus) -> Result<Option<Connection>> {
    let conn = connection(bus)?;
    let dbus = zbus::blocking::fdo::DBusProxy::new(&conn)?;
    let running = dbus.name_has_owner(bus_name()?)?;
    let startable = || -> Result<bool> { Ok(dbus.list_activatable_names()?.iter().any(|n| n.as_str() == BUS_NAME)) };
    Ok((running || startable()?).then_some(conn))
}

fn connection(bus: &Bus) -> Result<Connection> {
    let builder = match bus {
        Bus::Session => session_builder()?,
        Bus::Address(a) => zbus::blocking::connection::Builder::address(a.as_str())?,
    };
    builder.method_timeout(CALL_TIMEOUT).build().context("connecting to the session bus")
}

fn bus_name() -> Result<zbus::names::BusName<'static>> {
    Ok(zbus::names::BusName::try_from(BUS_NAME)?)
}

/// Waits for a keyring to start on `bus`: a keyring that starts a moment after Lodestar (both
/// started at login, where the bus can't start the keyring itself). The keyring's name gets an
/// owner (`NameOwnerChanged`). It stops listening when dropped.
pub struct Watch {
    conn: Connection,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Listen on `bus` for a keyring to start: `appeared` hears once when it does, or at once when
/// one is running already (it may have started between the last look and this one).
pub fn watch(bus: &Bus, appeared: crossbeam_channel::Sender<()>) -> Result<Watch> {
    let conn = connection(bus)?;
    let dbus = zbus::blocking::fdo::DBusProxy::new(&conn)?;
    // Listening before looking, so a keyring that starts in between isn't missed.
    let changes = dbus.receive_name_owner_changed_with_args(&[(0, BUS_NAME)])?;
    let running = dbus.name_has_owner(bus_name()?)?;
    let thread = std::thread::Builder::new().name("keyring-watch".into()).spawn(move || {
        let started = running
            || changes
                .into_iter()
                .any(|c| c.args().is_ok_and(|a| a.name.as_str() == BUS_NAME && a.new_owner.is_some()));
        if started {
            let _ = appeared.send(());
        }
    })?;
    Ok(Watch { conn, thread: Some(thread) })
}

impl Drop for Watch {
    fn drop(&mut self) {
        // Closing the connection ends the signals, and with them the thread.
        if let Err(e) = self.conn.clone().close() {
            log::debug!("keyring watch: closing its bus connection: {e}");
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(not(test))]
fn session_builder() -> Result<zbus::blocking::connection::Builder<'static>> {
    Ok(zbus::blocking::connection::Builder::session()?)
}

/// Tests never reach the desktop's real keyring, whatever the environment says.
#[cfg(test)]
fn session_builder() -> Result<zbus::blocking::connection::Builder<'static>> {
    bail!("tests use a private bus, never the session bus")
}

fn proxy<'a, P>(conn: &Connection, path: P, interface: &'a str) -> Result<Proxy<'a>>
where
    P: TryInto<ObjectPath<'a>>,
    P::Error: Into<zbus::Error>,
{
    Ok(zbus::blocking::proxy::Builder::new(conn)
        .destination(BUS_NAME)?
        .path(path)?
        .interface(interface)?
        .cache_properties(CacheProperties::No)
        .build()?)
}

fn is_none_path(p: &OwnedObjectPath) -> bool {
    p.as_str() == "/"
}

impl Keyring {
    /// Open a session and find the default collection. Nothing here asks the user anything:
    /// unlocking (`locked`, `unlock`) and setting up a keyring that has no default collection yet
    /// (`set_up`) are separate.
    pub fn open(conn: Connection, application: &str) -> Result<Keyring> {
        let service = proxy(&conn, SERVICE_PATH, SERVICE)?;
        let (_, session): (OwnedValue, OwnedObjectPath) =
            service.call("OpenSession", &("plain", Value::from(""))).context("opening a keyring session")?;
        let provider = provider_name(&conn);
        let collection: OwnedObjectPath = service.call("ReadAlias", &("default",))?;
        let collection = (!is_none_path(&collection)).then_some(collection);
        Ok(Keyring { conn, session, collection, application: application.to_string(), provider })
    }

    /// The keyring has a default collection to keep keys in.
    pub fn is_set_up(&self) -> bool {
        self.collection.is_some()
    }

    /// Make the default collection: the desktop asks the user to set up a keyring.
    pub fn set_up(&mut self) -> Result<Answer> {
        let service = proxy(&self.conn, SERVICE_PATH, SERVICE)?;
        let props: HashMap<&str, Value<'_>> =
            HashMap::from([("org.freedesktop.Secret.Collection.Label", Value::from("Default keyring"))]);
        let (made, prompt): (OwnedObjectPath, OwnedObjectPath) =
            service.call("CreateCollection", &(props, "default"))?;
        let made = if is_none_path(&made) {
            match prompt_for(&self.conn, &prompt)? {
                (Answer::Done, v) => OwnedObjectPath::try_from(v).context("the new keyring's path")?,
                (Answer::Declined, _) => return Ok(Answer::Declined),
            }
        } else {
            made
        };
        self.collection = Some(made);
        Ok(Answer::Done)
    }

    fn collection(&self) -> Result<&OwnedObjectPath> {
        self.collection.as_ref().ok_or_else(|| anyhow!("the keyring has no default collection"))
    }

    /// The default collection (where keys are stored) is locked.
    pub fn locked(&self) -> Result<bool> {
        Ok(proxy(&self.conn, self.collection()?, COLLECTION)?.get_property::<bool>("Locked")?)
    }

    /// Lodestar's items that are locked, in any collection.
    pub fn locked_items(&self) -> Result<Vec<OwnedObjectPath>> {
        Ok(self.search(None)?.1)
    }

    /// Ask the desktop to unlock the default collection and `items` (it shows its own password
    /// dialog).
    pub fn unlock(&self, items: Vec<OwnedObjectPath>) -> Result<Answer> {
        let service = proxy(&self.conn, SERVICE_PATH, SERVICE)?;
        let mut objects = vec![self.collection()?.clone()];
        objects.extend(items);
        let (_, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = service.call("Unlock", &(objects,))?;
        if is_none_path(&prompt) {
            return Ok(Answer::Done);
        }
        Ok(prompt_for(&self.conn, &prompt)?.0)
    }

    /// Lodestar's items as (unlocked, locked), in every collection: the user may have made
    /// another one the default since they were stored. Searching needs no unlock.
    fn search(&self, name: Option<&str>) -> Result<(Vec<OwnedObjectPath>, Vec<OwnedObjectPath>)> {
        let mut attrs = HashMap::from([("application", self.application.as_str())]);
        if let Some(n) = name {
            attrs.insert("name", n);
        }
        Ok(proxy(&self.conn, SERVICE_PATH, SERVICE)?.call("SearchItems", &(attrs,))?)
    }

    /// Lodestar has items in the keyring (locked or not).
    pub fn has_items(&self) -> Result<bool> {
        let (items, locked) = self.search(None)?;
        Ok(!items.is_empty() || !locked.is_empty())
    }

    /// Every Lodestar secret in the keyring, by name. Items still locked are left out.
    pub fn read_all(&self) -> Result<BTreeMap<String, String>> {
        // A keyring that kept an older copy of a key (one that doesn't replace items, or one in
        // another collection): the newest is the one Lodestar stored last.
        let mut newest: BTreeMap<String, (u64, Proxy<'_>)> = BTreeMap::new();
        for item in self.search(None)?.0 {
            let p = proxy(&self.conn, item, ITEM)?;
            let attrs: HashMap<String, String> = p.get_property("Attributes")?;
            let Some(name) = attrs.get("name") else { continue };
            let modified = p.get_property::<u64>("Modified").unwrap_or(0);
            if newest.get(name).is_none_or(|(m, _)| modified > *m) {
                newest.insert(name.clone(), (modified, p));
            }
        }
        newest.into_iter().map(|(name, (_, p))| Ok((name, self.secret_of(&p)?))).collect()
    }

    /// The names of Lodestar's unlocked items that are in another collection than the default.
    pub fn elsewhere(&self) -> Result<BTreeSet<String>> {
        let home: Vec<OwnedObjectPath> = proxy(&self.conn, self.collection()?, COLLECTION)?.get_property("Items")?;
        let mut names = BTreeSet::new();
        for item in self.search(None)?.0.into_iter().filter(|i| !home.contains(i)) {
            let attrs: HashMap<String, String> = proxy(&self.conn, item, ITEM)?.get_property("Attributes")?;
            names.extend(attrs.get("name").cloned());
        }
        Ok(names)
    }

    fn secret_of(&self, item: &Proxy<'_>) -> Result<String> {
        let (_, _, value, _): Secret = item.call("GetSecret", &(&self.session,))?;
        String::from_utf8(value).map_err(|_| anyhow!("a stored value isn't text"))
    }

    /// Store `value` under `name` (replacing what was there) and read it back. Declined: the
    /// keyring asked the user, who said no.
    pub fn put(&self, name: &str, label: &str, value: &str) -> Result<Answer> {
        let attrs: HashMap<&str, &str> = HashMap::from([("application", self.application.as_str()), ("name", name)]);
        let props: HashMap<&str, Value<'_>> = HashMap::from([
            ("org.freedesktop.Secret.Item.Label", Value::from(label)),
            ("org.freedesktop.Secret.Item.Attributes", Value::from(attrs)),
        ]);
        let secret: Secret = (self.session.clone(), vec![], value.as_bytes().to_vec(), "text/plain".into());
        let (mut item, prompt): (OwnedObjectPath, OwnedObjectPath) =
            proxy(&self.conn, self.collection()?, COLLECTION)?.call("CreateItem", &(props, secret, true))?;
        if is_none_path(&item) {
            match prompt_for(&self.conn, &prompt)? {
                (Answer::Done, v) => item = OwnedObjectPath::try_from(v).context("the stored item's path")?,
                (Answer::Declined, _) => return Ok(Answer::Declined),
            }
        }
        if self.secret_of(&proxy(&self.conn, &item, ITEM)?)? != value {
            bail!("the keyring gave back something else than it was given");
        }
        self.drop_older_copies(name, &item);
        Ok(Answer::Done)
    }

    /// Remove the copies of `name` other than `kept`: a keyring that doesn't replace an item
    /// when asked to, or one in a collection that is no longer the default. Nothing is asked
    /// for this: a copy that is locked or needs a prompt stays, and reading takes the newest
    /// anyway.
    fn drop_older_copies(&self, name: &str, kept: &OwnedObjectPath) {
        let Ok((items, locked)) = self.search(Some(name)) else { return };
        if !locked.is_empty() {
            log::info!("keyring: an older copy of {name} stays (its collection is locked)");
        }
        for item in items.iter().filter(|i| *i != kept) {
            let removed =
                proxy(&self.conn, item, ITEM).and_then(|p| Ok(p.call::<_, _, OwnedObjectPath>("Delete", &())?));
            match removed {
                Ok(prompt) if !is_none_path(&prompt) => {
                    log::info!("keyring: an older copy of {name} stays (removing it would ask the user)")
                }
                Ok(_) => {}
                Err(e) => log::warn!("keyring: removing an older copy of {name} failed ({e:#})"),
            }
        }
    }

    /// Remove every copy of `name`. A copy in a collection that is locked (an older default
    /// the user left locked) would come back into use once it is unlocked, so the desktop is
    /// asked to unlock that collection for the removal.
    pub fn delete(&self, name: &str) -> Result<Removed> {
        let (items, locked) = self.search(Some(name))?;
        if self.delete_items(&items)? == Answer::Declined {
            return Ok(Removed::Declined);
        }
        if locked.is_empty() {
            return Ok(Removed::All);
        }
        if self.unlock(locked)? == Answer::Declined {
            return Ok(Removed::CopyLeft);
        }
        let (items, locked) = self.search(Some(name))?;
        if self.delete_items(&items)? == Answer::Declined || !locked.is_empty() {
            return Ok(Removed::CopyLeft);
        }
        Ok(Removed::All)
    }

    /// Remove `items`, asking the user when the keyring wants to.
    fn delete_items(&self, items: &[OwnedObjectPath]) -> Result<Answer> {
        for item in items {
            let prompt: OwnedObjectPath = proxy(&self.conn, item, ITEM)?.call("Delete", &())?;
            if !is_none_path(&prompt) && prompt_for(&self.conn, &prompt)?.0 == Answer::Declined {
                return Ok(Answer::Declined);
            }
        }
        Ok(Answer::Done)
    }

    /// Remove the copies of `name` that can go without asking the user (a key the user cleared
    /// while a copy was out of reach). True when no copy is left.
    pub fn delete_quietly(&self, name: &str) -> Result<bool> {
        for item in self.search(Some(name))?.0 {
            let prompt: OwnedObjectPath = proxy(&self.conn, &item, ITEM)?.call("Delete", &())?;
            if !is_none_path(&prompt) {
                log::info!("keyring: a cleared copy of {name} stays (removing it would ask the user)");
            }
        }
        let (items, locked) = self.search(Some(name))?;
        Ok(items.is_empty() && locked.is_empty())
    }
}

/// Show a prompt and wait for the user's answer (the `Completed` signal) with its result.
fn prompt_for(conn: &Connection, path: &OwnedObjectPath) -> Result<(Answer, OwnedValue)> {
    let p = proxy(conn, path, PROMPT)?;
    // Listening before asking, so the answer can't come before anyone listens.
    let mut answers = p.receive_signal("Completed")?;
    p.call::<_, _, ()>("Prompt", &("",))?;
    let msg = answers.next().ok_or_else(|| anyhow!("the keyring's prompt went away"))?;
    let (dismissed, result): (bool, OwnedValue) = msg.body().deserialize()?;
    Ok((if dismissed { Answer::Declined } else { Answer::Done }, result))
}

/// The keyring program's everyday name, from the process that owns the bus name.
fn provider_name(conn: &Connection) -> Option<String> {
    let dbus = zbus::blocking::fdo::DBusProxy::new(conn).ok()?;
    let pid = dbus.get_connection_unix_process_id(zbus::names::BusName::try_from(BUS_NAME).ok()?).ok()?;
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    provider_for(comm.trim()).map(str::to_string)
}

/// "KDE Wallet" for kwalletd6 … (None: unknown).
pub fn provider_for(program: &str) -> Option<&'static str> {
    let p = program.to_ascii_lowercase();
    PROVIDERS.iter().find(|(starts, ..)| starts.iter().any(|s| p.starts_with(s))).map(|&(_, _, name)| name)
}

/// The keyring programs Lodestar can name: how their program names start, a plain word for
/// config.toml (`Config::wallet_program`; the everyday name may have a credential word in it,
/// which would make a broken config.toml look like it held a key), and the everyday name.
const PROVIDERS: &[(&[&str], &str, &str)] = &[
    (&["kwalletd", "ksecretd"], "kde", "KDE Wallet"),
    (&["gnome-keyring"], "gnome", "GNOME Keyring"),
    (&["keepassxc"], "keepassxc", "KeePassXC"),
];

/// The plain word config.toml keeps for the keyring `name` ([`provider_for`]'s).
pub fn provider_word(name: &str) -> Option<&'static str> {
    PROVIDERS.iter().find(|&&(_, _, n)| n == name).map(|&(_, word, _)| word)
}

/// The everyday name of the keyring config.toml calls `word`.
pub fn provider_named(word: &str) -> Option<&'static str> {
    PROVIDERS.iter().find(|&&(_, w, _)| w == word).map(|&(_, _, name)| name)
}
