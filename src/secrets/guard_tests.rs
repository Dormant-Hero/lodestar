//! A guard for every credential Lodestar keeps, now and later: none may reach config.toml.
//!
//! The settings are filled field by field from serde's own list of each struct's fields (`Fill`,
//! a deserializer that answers every field with a value it can recognise), saved the way
//! config.toml is written, and the result is searched. A field whose name says it holds a
//! credential must be left out of config.toml (`#[serde(skip_serializing)]`) and kept by the
//! secrets module (`KNOWN`). Adding one without both fails here.

use super::*;
use serde::de::{self, DeserializeSeed, IntoDeserializer, Visitor};
use std::cell::RefCell;

/// What a credential is called, anywhere in a setting's whole path ("romm.password").
fn looks_like_a_credential(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    ["key", "token", "secret", "password", "passwd", "credential", "auth"].iter().any(|w| p.contains(w))
}

/// Settings whose path matches [`looks_like_a_credential`] but that hold no credential.
const NOT_CREDENTIALS: &[(&str, &str)] = &[
    // The names of the keys kept in the keyring (secrets.rs), never their values.
    ("keys_in_keyring", "names of keys only"),
    // The names of keys the user cleared while a copy stayed in the keyring, never values.
    ("keys_cleared", "names of keys only"),
    // The names of keys a broken config.toml lost, for Settings to ask for, never values.
    ("keys_lost", "names of keys only"),
    ("keys_lost.names", "names of keys only"),
    ("keys_lost.in_addons", "whether one was an add-on's"),
];

fn allowed(path: &str) -> bool {
    NOT_CREDENTIALS.iter().any(|(p, _)| *p == path)
}

/// Settings `Fill` can't fill, with why: each is checked to hold no credential by other means.
const NOT_FILLED: &[(&str, &str)] = &[
    // Pad buttons (or an older preset's name), read either way: no text of the user's own.
    ("controller.menu_combo", "a list of pad buttons"),
    // On / off / automatic, read from a word or an older true / false.
    ("controller.music", "on, off or automatic"),
    ("controller.nav_sounds", "on, off or automatic"),
];

#[derive(Debug)]
struct FillError {
    msg: String,
    /// The setting that failed (None until the struct holding it says which).
    path: Option<String>,
}

impl std::fmt::Display for FillError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (at {:?})", self.msg, self.path)
    }
}

impl std::error::Error for FillError {}

impl de::Error for FillError {
    fn custom<T: std::fmt::Display>(msg: T) -> Self {
        FillError { msg: msg.to_string(), path: None }
    }
}

/// One filling run: what it saw, and the settings it leaves to their defaults.
#[derive(Default)]
struct Run {
    /// Settings that failed in an earlier run, left out (their defaults stay).
    skip: BTreeSet<String>,
    /// Every struct field met, by whole path.
    fields: RefCell<BTreeSet<String>>,
}

/// A deserializer that fills whatever is asked of it: every field of a struct, one entry of a
/// map ("entry") or list, `Some` for options, the first variant of an enum, and a string that
/// names its own path, so it can be found in the output.
#[derive(Clone, Copy)]
struct Fill<'a> {
    path: &'a str,
    run: &'a Run,
    /// A map's key: a plain name, so it doesn't read as a setting's name in the output.
    key: bool,
}

fn join(path: &str, name: &str) -> String {
    if path.is_empty() { name.to_string() } else { format!("{path}.{name}") }
}

/// The value `Fill` gives the string at `path`.
fn filled(path: &str) -> String {
    format!("FILLED<{path}>")
}

impl<'de> de::Deserializer<'de> for Fill<'_> {
    type Error = FillError;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, FillError> {
        // A value of any shape (a custom reader): nothing to tell what it should be.
        Err(FillError { msg: "reads any value".into(), path: Some(self.path.to_string()) })
    }
    fn deserialize_bool<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_bool(true)
    }
    fn deserialize_i8<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_i8(1)
    }
    fn deserialize_i16<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_i16(1)
    }
    fn deserialize_i32<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_i32(1)
    }
    fn deserialize_i64<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_i64(1)
    }
    fn deserialize_u8<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_u8(1)
    }
    fn deserialize_u16<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_u16(1)
    }
    fn deserialize_u32<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_u32(1)
    }
    fn deserialize_u64<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_u64(1)
    }
    fn deserialize_f32<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_f32(1.0)
    }
    fn deserialize_f64<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_f64(1.0)
    }
    fn deserialize_char<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_char('x')
    }
    fn deserialize_str<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_string(if self.key { "entry".into() } else { filled(self.path) })
    }
    fn deserialize_string<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        self.deserialize_str(v)
    }
    fn deserialize_bytes<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_byte_buf(filled(self.path).into_bytes())
    }
    fn deserialize_byte_buf<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        self.deserialize_bytes(v)
    }
    fn deserialize_option<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_some(self)
    }
    fn deserialize_unit<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_unit()
    }
    fn deserialize_unit_struct<V: Visitor<'de>>(self, _: &'static str, v: V) -> Result<V::Value, FillError> {
        v.visit_unit()
    }
    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _: &'static str, v: V) -> Result<V::Value, FillError> {
        v.visit_newtype_struct(self)
    }
    fn deserialize_seq<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_seq(Items { fill: self, left: 1 })
    }
    fn deserialize_tuple<V: Visitor<'de>>(self, len: usize, v: V) -> Result<V::Value, FillError> {
        v.visit_seq(Items { fill: self, left: len })
    }
    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        len: usize,
        v: V,
    ) -> Result<V::Value, FillError> {
        v.visit_seq(Items { fill: self, left: len })
    }
    fn deserialize_map<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        let path = join(self.path, "entry");
        let fields = if self.run.skip.contains(&path) { vec![] } else { vec![("entry".into(), path)] };
        v.visit_map(Entries { fill: self, fields, at: 0, map: true })
    }
    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, FillError> {
        let fields: Vec<(String, String)> = fields
            .iter()
            .map(|f| (f.to_string(), join(self.path, f)))
            .filter(|(_, p)| !self.run.skip.contains(p))
            .collect();
        self.run.fields.borrow_mut().extend(fields.iter().map(|(_, p)| p.clone()));
        v.visit_map(Entries { fill: self, fields, at: 0, map: false })
    }
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        variants: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, FillError> {
        v.visit_enum(Variant { fill: self, name: variants[0] })
    }
    fn deserialize_identifier<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        self.deserialize_str(v)
    }
    fn deserialize_ignored_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, FillError> {
        v.visit_unit()
    }
}

struct Items<'a> {
    fill: Fill<'a>,
    left: usize,
}

impl<'de> de::SeqAccess<'de> for Items<'_> {
    type Error = FillError;
    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, FillError> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        seed.deserialize(self.fill).map(Some)
    }
}

/// A struct's fields, or a map's one entry, as (key, whole path).
struct Entries<'a> {
    fill: Fill<'a>,
    fields: Vec<(String, String)>,
    at: usize,
    map: bool,
}

impl<'de> de::MapAccess<'de> for Entries<'_> {
    type Error = FillError;
    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, FillError> {
        let Some((name, path)) = self.fields.get(self.at) else { return Ok(None) };
        if self.map {
            return seed.deserialize(Fill { path, key: true, ..self.fill }).map(Some);
        }
        seed.deserialize(name.as_str().into_deserializer()).map(Some)
    }
    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, FillError> {
        let path = &self.fields[self.at].1;
        self.at += 1;
        seed.deserialize(Fill { path, key: false, ..self.fill }).map_err(|mut e| {
            e.path.get_or_insert_with(|| path.clone());
            e
        })
    }
}

struct Variant<'a> {
    fill: Fill<'a>,
    name: &'static str,
}

impl<'de, 'a> de::EnumAccess<'de> for Variant<'a> {
    type Error = FillError;
    type Variant = Fill<'a>;
    fn variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<(T::Value, Fill<'a>), FillError> {
        let v = seed.deserialize(self.name.into_deserializer())?;
        Ok((v, self.fill))
    }
}

impl<'de> de::VariantAccess<'de> for Fill<'_> {
    type Error = FillError;
    fn unit_variant(self) -> Result<(), FillError> {
        Ok(())
    }
    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, FillError> {
        seed.deserialize(self)
    }
    fn tuple_variant<V: Visitor<'de>>(self, len: usize, v: V) -> Result<V::Value, FillError> {
        de::Deserializer::deserialize_tuple(self, len, v)
    }
    fn struct_variant<V: Visitor<'de>>(self, fields: &'static [&'static str], v: V) -> Result<V::Value, FillError> {
        de::Deserializer::deserialize_struct(self, "", fields, v)
    }
}

/// A `T` with every field filled, below `path`, and every field path met. Fields that can't be
/// filled keep their defaults, and are returned too.
fn fill<T: serde::de::DeserializeOwned>(path: &str) -> (T, BTreeSet<String>, BTreeMap<String, String>) {
    let mut skip: BTreeMap<String, String> = BTreeMap::new();
    loop {
        let run = Run { skip: skip.keys().cloned().collect(), ..Default::default() };
        match T::deserialize(Fill { path, run: &run, key: false }) {
            Ok(t) => return (t, run.fields.into_inner(), skip),
            Err(e) => {
                let at = e.path.clone().unwrap_or_else(|| panic!("filling the settings failed: {e}"));
                assert!(skip.insert(at.clone(), e.msg.clone()).is_none(), "{at} failed again: {e}");
            }
        }
    }
}

/// Every setting path in config.toml `text` (tables and values; a list's items under its own).
fn paths_in(text: &str) -> Vec<String> {
    fn walk(prefix: &str, v: &toml::Value, out: &mut Vec<String>) {
        match v {
            toml::Value::Table(t) => {
                for (k, v) in t {
                    let p = join(prefix, k);
                    out.push(p.clone());
                    walk(&p, v, out);
                }
            }
            toml::Value::Array(items) => items.iter().for_each(|i| walk(prefix, i, out)),
            _ => {}
        }
    }
    let mut out = vec![];
    walk("", &toml::Value::Table(toml::from_str(text).expect("config.toml as written")), &mut out);
    out
}

/// Every setting filled, saved as config.toml is: no setting named like a credential is in
/// it, and every such setting is one the secrets module keeps (`KNOWN`).
#[test]
fn no_credential_ever_reaches_config_toml() {
    let (mut c, mut fields, not_filled) = fill::<Config>("");
    // The game options read any value (to drop only the bad ones), so they are filled on their own.
    let (options, option_fields, options_not_filled) = fill::<crate::game_options::GameOptions>("game_options");
    assert!(options_not_filled.is_empty(), "{options_not_filled:?}");
    fields.extend(option_fields);
    c.game_options = options.clone();
    c.game_options_by_source = BTreeMap::from([("entry".to_string(), options)]);
    let expected: BTreeSet<&str> = ["game_options", "game_options_by_source.entry"]
        .into_iter()
        .chain(NOT_FILLED.iter().map(|(p, _)| *p))
        .collect();
    let not_filled: BTreeMap<&str, &str> = not_filled.iter().map(|(p, e)| (p.as_str(), e.as_str())).collect();
    assert_eq!(
        not_filled.keys().copied().collect::<BTreeSet<_>>(),
        expected,
        "settings the guard can't fill ({not_filled:?}): fill them, or list them in NOT_FILLED with why they \
         hold no credential"
    );

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("config.toml");
    c.save(&file).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    // The filling works: an ordinary setting is written with its value.
    assert!(text.contains(&filled("romm.url")) && fields.len() > 100, "{} fields:\n{text}", fields.len());

    let written: Vec<String> =
        paths_in(&text).into_iter().filter(|p| looks_like_a_credential(p) && !allowed(p)).collect();
    assert!(
        written.is_empty(),
        "config.toml has settings named like credentials: {written:?}. Keep them with the secrets module \
         (secrets.rs `KNOWN`, `#[serde(skip_serializing)]`), or list them in NOT_CREDENTIALS with why they \
         hold none"
    );

    let known: BTreeSet<String> = KNOWN.iter().map(|k| k.path.join(".")).collect();
    for f in fields.iter().filter(|f| looks_like_a_credential(f) && !allowed(f)) {
        assert!(known.contains(f), "{f} looks like a credential but isn't kept by the secrets module (KNOWN)");
        assert!(!text.contains(&filled(f)), "{f} is written to config.toml");
    }
    // And every one the module keeps is a real setting, filled and left out, also those not
    // named like a credential (`romm.username`).
    let paths: BTreeSet<String> = paths_in(&text).into_iter().collect();
    for k in &known {
        assert!(fields.contains(k), "KNOWN names {k}, which isn't a setting");
        assert!(
            !paths.contains(k) && !text.contains(&filled(k)),
            "{k} is kept by the secrets module but written to config.toml"
        );
    }
    for (p, why) in NOT_CREDENTIALS {
        assert!(fields.contains(*p), "NOT_CREDENTIALS lists {p} ({why}), which isn't a setting any more");
    }
}

/// The values a `T` (an enum of unit variants) can take, by their names in a file.
fn variants<T: serde::de::DeserializeOwned>() -> Vec<(String, T)> {
    struct Names(RefCell<Vec<&'static str>>);
    impl<'de> de::Deserializer<'de> for &Names {
        type Error = FillError;
        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, FillError> {
            Err(de::Error::custom("not an enum"))
        }
        fn deserialize_enum<V: Visitor<'de>>(
            self,
            _: &'static str,
            variants: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, FillError> {
            *self.0.borrow_mut() = variants.to_vec();
            Err(de::Error::custom("only the names were wanted"))
        }
        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option unit
            unit_struct newtype_struct seq tuple tuple_struct map struct identifier ignored_any
        }
    }
    let names = Names(RefCell::default());
    let _ = T::deserialize(&names);
    let found = names.0.into_inner();
    assert!(!found.is_empty(), "not an enum");
    found
        .into_iter()
        .map(|n| {
            let v = T::deserialize(n.into_deserializer() as de::value::StrDeserializer<'_, de::value::Error>)
                .unwrap_or_else(|e| panic!("{n}: {e}"));
            (n.to_string(), v)
        })
        .collect()
}

/// Every kind of add-on setting, through a start and a save: a kind named like a credential
/// ("secret") is kept by the secrets module, never in config.toml; the others are written there.
#[test]
fn no_addon_credential_ever_reaches_config_toml() {
    use crate::addons::SettingKind;
    let kinds = variants::<SettingKind>();
    assert!(
        kinds.iter().any(|(n, _)| looks_like_a_credential(n)),
        "{:?}",
        kinds.iter().map(|k| &k.0).collect::<Vec<_>>()
    );
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let dir = st.paths.data_dir.join("addons").join("guard");
    let mut manifest = "id = \"guard\"\nkind = \"metadata\"\nexec = \"main.sh\"\n".to_string();
    for (name, _) in &kinds {
        manifest += &format!("\n[[settings]]\nkey = \"field_{name}\"\nkind = \"{name}\"\n");
    }
    crate::test_support::write_file(&dir.join("addon.toml"), manifest);
    crate::test_support::write_exe(&dir.join("main.sh"), "#!/bin/sh\n");
    st.addons.refresh();
    let secret: BTreeSet<(&str, &str)> = crate::addons::secret_fields(st.addons.list()).collect();
    for (name, kind) in &kinds {
        let key = format!("field_{name}");
        let is_secret = secret.contains(&("guard", key.as_str()));
        assert_eq!(is_secret, looks_like_a_credential(name), "add-on setting kind {name} ({kind:?})");
        st.config.addons.settings.entry("guard".into()).or_default().insert(key, filled(name));
    }
    let file = st.paths.config_file();
    st.config.save(&file).unwrap();
    st.config = Config::load_file(&file);
    st.start_secrets(None, false);
    assert!(st.poll_until(std::time::Duration::from_secs(20), |st| st.config.secrets_in_file.values().is_empty()));
    let text = std::fs::read_to_string(&file).unwrap();
    for (name, _) in &kinds {
        assert_eq!(text.contains(&filled(name)), !looks_like_a_credential(name), "kind {name}:\n{text}");
    }
}
