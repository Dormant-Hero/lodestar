//! `addon.toml` parsing and validation. Nothing here runs code.

use super::{AddonKind, Manifest, SettingKind};
use std::path::{Component, Path, PathBuf};

pub const MANIFEST_FILE: &str = "addon.toml";
pub const DEFAULT_TIMEOUT_SECS: u64 = 30;
pub const MAX_TIMEOUT_SECS: u64 = 600;
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
const MAX_ID_LEN: usize = 64;
/// The oldest and the newest add-on contract this Lodestar speaks. A manifest without
/// `contract` is contract 1 (the shape before 0.18.10); contract 2 added capabilities, the icon,
/// the library label and `LODESTAR_CONTRACT`. An add-on written for a newer contract is shown
/// with an error and never run (see [`contract_error`]).
pub const CONTRACT_MIN: u32 = 1;
pub const CONTRACT_MAX: u32 = 2;
/// Capabilities this Lodestar understands. Unknown words are kept (`Manifest::unsupported`)
/// and shown as "needs a newer Lodestar", never an error: a later contract may add them.
pub const KNOWN_CAPABILITIES: [&str; 4] = [CAP_LIBRARY, CAP_METADATA, CAP_INSTALL, CAP_ACTIONS];
pub const CAP_LIBRARY: &str = "library";
pub const CAP_METADATA: &str = "metadata";
pub const CAP_INSTALL: &str = "install";
/// Menu items of its own (`[[actions]]`, see `addons::actions`).
pub const CAP_ACTIONS: &str = "actions";
/// Most `[[actions]]` one add-on may declare.
pub const MAX_ACTIONS: usize = 20;
/// Largest add-on icon (PNG or SVG).
pub const MAX_ICON_BYTES: u64 = 512 * 1024;
const MAX_LABEL_LEN: usize = 60;

/// Add-on ids: 1–64 of `[a-z0-9-_.]`, not starting with `.` (hidden folders) — the id is also the
/// folder name, so this is what keeps `remove("../x")` and friends harmless.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_LEN
        && !id.starts_with('.')
        && id.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.'))
}

/// Setting keys: 1–64 of `[A-Za-z0-9-_]`.
pub fn valid_setting_key(k: &str) -> bool {
    !k.is_empty() && k.len() <= 64 && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Read `<dir>/addon.toml` (regular file, size-capped) and validate it.
pub fn load(dir: &Path) -> anyhow::Result<Manifest> {
    let path = dir.join(MANIFEST_FILE);
    let meta = std::fs::metadata(&path).map_err(|e| anyhow::anyhow!("{MANIFEST_FILE}: {e}"))?;
    if !meta.is_file() {
        anyhow::bail!("{MANIFEST_FILE} is not a regular file");
    }
    if meta.len() > MAX_MANIFEST_BYTES {
        anyhow::bail!("{MANIFEST_FILE} is too large");
    }
    let text = std::fs::read_to_string(&path).map_err(|e| anyhow::anyhow!("{MANIFEST_FILE}: {e}"))?;
    parse(&text)
}

/// Parse and validate manifest text (does not look at the file system).
pub fn parse(text: &str) -> anyhow::Result<Manifest> {
    let mut table: toml::Table =
        toml::from_str(text).map_err(|e| anyhow::anyhow!("{MANIFEST_FILE}: {}", e.message()))?;
    let contract = match table.get("contract") {
        None => CONTRACT_MIN,
        Some(v) => v
            .as_integer()
            .filter(|n| *n >= 0)
            .map(|n| u32::try_from(n).unwrap_or(u32::MAX))
            .ok_or_else(|| anyhow::anyhow!("{MANIFEST_FILE}: `contract` must be a whole number"))?,
    };
    if contract > CONTRACT_MAX {
        // Written for a newer Lodestar: its other fields may follow rules this one doesn't
        // know, so only what names it is read (the card shows it, `contract_error` says why).
        return newer_contract(&table, contract);
    }
    if contract <= CONTRACT_MIN {
        lenient_v1(&mut table);
    }
    let mut m: Manifest = toml::Value::Table(table)
        .try_into()
        .map_err(|e: toml::de::Error| anyhow::anyhow!("{MANIFEST_FILE}: {}", e.message()))?;
    m.id = m.id.trim().to_string();
    m.name = m.name.trim().to_string();
    m.exec = m.exec.trim().to_string();
    if m.id.is_empty() {
        anyhow::bail!("{MANIFEST_FILE}: `id` is missing");
    }
    if !valid_id(&m.id) {
        anyhow::bail!("{MANIFEST_FILE}: id \"{}\" may only use a-z, 0-9, '-', '_' and '.' (max {MAX_ID_LEN})", m.id);
    }
    if m.name.is_empty() {
        m.name = m.id.clone();
    }
    if m.exec.is_empty() {
        anyhow::bail!("{MANIFEST_FILE}: `exec` is missing");
    }
    check_relative_path("exec", &m.exec)?;
    if m.timeout_secs == 0 {
        m.timeout_secs = DEFAULT_TIMEOUT_SECS;
    }
    m.timeout_secs = m.timeout_secs.min(MAX_TIMEOUT_SECS);
    validate_v2(&mut m)?;
    let mut seen = std::collections::HashSet::new();
    for f in &mut m.settings {
        f.key = f.key.trim().to_string();
        if !valid_setting_key(&f.key) {
            anyhow::bail!("{MANIFEST_FILE}: setting key \"{}\" may only use letters, digits, '-' and '_'", f.key);
        }
        if !seen.insert(f.key.clone()) {
            anyhow::bail!("{MANIFEST_FILE}: setting \"{}\" is declared twice", f.key);
        }
        if f.label.trim().is_empty() {
            f.label = f.key.clone();
        }
        if f.kind == SettingKind::Toggle && !matches!(f.default.as_str(), "" | "true" | "false") {
            anyhow::bail!("{MANIFEST_FILE}: toggle \"{}\" default must be \"true\" or \"false\"", f.key);
        }
    }
    Ok(m)
}

/// The contract 2 fields: `contract`, `capabilities` (with the `kind` mapping for contract 1),
/// `icon`'s path, `homepage`, the library label. A contract newer than this Lodestar speaks is
/// not an error here: the add-on loads with [`contract_error`] on its card instead (its manifest
/// may use rules this version doesn't know, so nothing after the contract number is checked).
fn validate_v2(m: &mut Manifest) -> anyhow::Result<()> {
    if m.contract == 0 {
        m.contract = CONTRACT_MIN;
    }
    if m.contract > CONTRACT_MAX {
        return Ok(());
    }
    let mut caps: Vec<String> = vec![];
    for c in &m.capabilities {
        let c = c.trim().to_lowercase();
        if !c.is_empty() && !caps.contains(&c) {
            caps.push(c);
        }
    }
    // `capabilities` wins over `kind`; a contract 1 manifest usually has only `kind`.
    if caps.is_empty() {
        if m.contract >= 2 {
            anyhow::bail!("{MANIFEST_FILE}: a contract {} add-on lists its `capabilities`", m.contract);
        }
        match m.kind {
            AddonKind::Library => {
                caps.push(CAP_LIBRARY.into());
                // Contract 1 could not say whether `install` works, so the buttons always showed.
                m.v1_install_buttons = true;
            }
            AddonKind::Metadata => caps.push(CAP_METADATA.into()),
            AddonKind::Generic => {}
        }
    }
    m.capabilities = caps;
    if let Some(icon) = m.icon.as_deref().map(str::trim) {
        if icon.is_empty() {
            m.icon = None;
        } else {
            match check_relative_path("icon", icon) {
                Ok(()) => m.icon = Some(icon.to_string()),
                // Contract 1 had no `icon`: a key of that name was never read, so it isn't
                // an error now either.
                Err(_) if m.contract <= CONTRACT_MIN => m.icon = None,
                Err(e) => return Err(e),
            }
        }
    }
    m.homepage = m.homepage.trim().to_string();
    m.licence = m.licence.trim().to_string();
    m.library.label = visible_text(&m.library.label);
    if m.library.label.is_empty() {
        m.library.label = visible_text(&m.name);
    }
    m.library.label = super::run::clip(&m.library.label, MAX_LABEL_LEN);
    validate_actions(m)
}

/// `[[actions]]`: each with an id (letters, digits, '-', '_'; once per add-on), a label (the
/// id when left out) and a scope ("game" when left out). A scope this Lodestar doesn't know
/// is kept and never shown (a later Lodestar may place it). Declaring actions needs the
/// `actions` capability.
fn validate_actions(m: &mut Manifest) -> anyhow::Result<()> {
    if m.actions.is_empty() {
        return Ok(());
    }
    if !m.has(CAP_ACTIONS) {
        anyhow::bail!("{MANIFEST_FILE}: an add-on with [[actions]] lists \"actions\" among its `capabilities`");
    }
    if m.actions.len() > MAX_ACTIONS {
        anyhow::bail!("{MANIFEST_FILE}: at most {MAX_ACTIONS} [[actions]]");
    }
    let mut seen = std::collections::HashSet::new();
    for a in &mut m.actions {
        a.id = a.id.trim().to_string();
        if !valid_setting_key(&a.id) {
            anyhow::bail!("{MANIFEST_FILE}: action id \"{}\" may only use letters, digits, '-' and '_'", a.id);
        }
        if !seen.insert(a.id.clone()) {
            anyhow::bail!("{MANIFEST_FILE}: action \"{}\" is declared twice", a.id);
        }
        a.label = a.label.trim().to_string();
        if a.label.is_empty() || a.label.chars().any(hidden_char) {
            a.label = a.id.clone();
        }
        a.label = super::run::clip(&a.label, MAX_LABEL_LEN);
        a.scope = a.scope.trim().to_lowercase();
        if a.scope.is_empty() {
            a.scope = super::ActionDecl::GAME.into();
        }
    }
    Ok(())
}

/// Contract 1 manifests: keys that contract 2 added but that such a manifest may already use
/// in another shape (they were ignored then) are dropped, so the manifest loads as it did.
fn lenient_v1(t: &mut toml::Table) {
    let str_list = |v: &toml::Value| v.as_array().is_some_and(|a| a.iter().all(toml::Value::is_str));
    for key in ["icon", "homepage", "licence"] {
        if t.get(key).is_some_and(|v| !v.is_str()) {
            t.remove(key);
        }
    }
    if t.get("library").is_some_and(|v| !v.is_table()) {
        t.remove("library");
    }
    if t.get("capabilities").is_some_and(|v| !str_list(v)) {
        t.remove("capabilities");
    }
    // Contract 1 had no menu items: a key of that name was never read, and still isn't.
    t.remove("actions");
    if let Some(lib) = t.get_mut("library").and_then(toml::Value::as_table_mut) {
        if lib.get("label").is_some_and(|v| !v.is_str()) {
            lib.remove("label");
        }
        if lib.get("fill_missing_by_name").is_some_and(|v| !v.is_bool()) {
            lib.remove("fill_missing_by_name");
        }
    }
}

/// The manifest of an add-on written for a newer contract: its id, names and description.
fn newer_contract(t: &toml::Table, contract: u32) -> anyhow::Result<Manifest> {
    let s = |k: &str| t.get(k).and_then(toml::Value::as_str).unwrap_or("").trim().to_string();
    let mut m = Manifest {
        id: s("id"),
        name: s("name"),
        author: s("author"),
        version: s("version"),
        description: s("description"),
        contract,
        ..Default::default()
    };
    if m.id.is_empty() {
        anyhow::bail!("{MANIFEST_FILE}: `id` is missing");
    }
    if !valid_id(&m.id) {
        anyhow::bail!("{MANIFEST_FILE}: id \"{}\" may only use a-z, 0-9, '-', '_' and '.' (max {MAX_ID_LEN})", m.id);
    }
    if m.name.is_empty() {
        m.name = m.id.clone();
    }
    // Its wish about title searches holds while it waits for a newer Lodestar.
    if let Some(b) = t.get("library").and_then(|l| l.get("fill_missing_by_name")).and_then(toml::Value::as_bool) {
        m.library.fill_missing_by_name = b;
    }
    Ok(m)
}

/// The error of an add-on whose contract is newer than this Lodestar speaks, for its card.
pub fn contract_error(m: &Manifest) -> Option<String> {
    (m.contract > CONTRACT_MAX).then(|| {
        format!(
            "Needs a newer Lodestar: it was written for add-on contract {}, this Lodestar speaks up to {CONTRACT_MAX}",
            m.contract
        )
    })
}

/// A character that shows nothing or changes how the text around it reads (control
/// characters, right-to-left overrides and isolates): kept out of what an add-on gets shown.
pub fn hidden_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// `s` without [`hidden_char`]s, trimmed: a source label as it may be shown.
pub fn visible_text(s: &str) -> String {
    s.chars().filter(|c| !hidden_char(*c)).collect::<String>().trim().to_string()
}

/// `exec` and `icon` must be plain relative paths inside the add-on folder.
fn check_relative_path(field: &str, value: &str) -> anyhow::Result<()> {
    let p = Path::new(value);
    if p.is_absolute() {
        anyhow::bail!("{MANIFEST_FILE}: {field} must be relative to the add-on folder, not \"{value}\"");
    }
    for c in p.components() {
        match c {
            Component::Normal(_) | Component::CurDir => {}
            _ => {
                anyhow::bail!("{MANIFEST_FILE}: {field} \"{value}\" must stay inside the add-on folder")
            }
        }
    }
    Ok(())
}

/// The executable as an absolute path, after checking it exists, is a regular executable file and
/// — with symlinks resolved — still lies inside the add-on folder.
pub fn resolve_exec(dir: &Path, exec: &str) -> anyhow::Result<PathBuf> {
    check_relative_path("exec", exec)?;
    let (real, meta) = resolve_inside(dir, exec, "executable")?;
    use std::os::unix::fs::PermissionsExt;
    if meta.permissions().mode() & 0o111 == 0 {
        anyhow::bail!("\"{exec}\" is not executable (chmod +x {exec})");
    }
    if is_setid(meta.permissions().mode()) {
        anyhow::bail!("\"{exec}\" has the setuid or setgid bit set, which add-ons may not use");
    }
    Ok(real)
}

/// The icon as an absolute path, after checking it exists inside the add-on folder (symlinks
/// resolved), is a PNG or SVG by its content and is at most 512 KB. A failing icon is not a
/// broken add-on: the caller shows the reason and the generic shape instead.
pub fn resolve_icon(dir: &Path, icon: &str) -> anyhow::Result<PathBuf> {
    check_relative_path("icon", icon)?;
    let (real, meta) = resolve_inside(dir, icon, "icon")?;
    if meta.len() > MAX_ICON_BYTES {
        anyhow::bail!("icon \"{icon}\" is larger than {} KB", MAX_ICON_BYTES / 1024);
    }
    let mut head = [0u8; 512];
    let n = {
        use std::io::Read;
        let mut f = std::fs::File::open(&real)?;
        let mut n = 0;
        while n < head.len() {
            match f.read(&mut head[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        }
        n
    };
    if !is_png_or_svg(&head[..n]) {
        anyhow::bail!("icon \"{icon}\" is not a PNG or SVG file");
    }
    Ok(real)
}

/// PNG by its signature; SVG when the text (after a BOM, whitespace, comments, an XML
/// declaration or a doctype) opens an `<svg` element.
pub fn is_png_or_svg(head: &[u8]) -> bool {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        return true;
    }
    let text = String::from_utf8_lossy(head);
    let mut rest = text.trim_start_matches('\u{feff}').trim_start();
    loop {
        if rest.starts_with("<svg") {
            return true;
        }
        let skip = if rest.starts_with("<?") {
            rest.find("?>").map(|i| i + 2)
        } else if rest.starts_with("<!--") {
            rest.find("-->").map(|i| i + 3)
        } else if rest.starts_with("<!") {
            rest.find('>').map(|i| i + 1)
        } else {
            None
        };
        match skip {
            Some(i) => rest = rest[i..].trim_start(),
            None => return false,
        }
    }
}

/// The setuid or setgid bit of a file mode.
pub fn is_setid(mode: u32) -> bool {
    mode & 0o6000 != 0
}

/// `<dir>/<rel>` canonicalised: must exist, be a regular file and lie inside `dir`.
fn resolve_inside(dir: &Path, rel: &str, what: &str) -> anyhow::Result<(PathBuf, std::fs::Metadata)> {
    let root = std::fs::canonicalize(dir).map_err(|e| anyhow::anyhow!("add-on folder: {e}"))?;
    let path = root.join(rel);
    let real = std::fs::canonicalize(&path).map_err(|_| anyhow::anyhow!("{what} \"{rel}\" not found"))?;
    if !real.starts_with(&root) {
        anyhow::bail!("{what} \"{rel}\" points outside the add-on folder");
    }
    let meta = std::fs::metadata(&real)?;
    if !meta.is_file() {
        anyhow::bail!("{what} \"{rel}\" is not a file");
    }
    Ok((real, meta))
}
