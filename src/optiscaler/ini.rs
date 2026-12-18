//! OptiScaler.ini: Lodestar changes only the few keys behind its own choices, in place, and
//! leaves every other byte as OptiScaler shipped it (or as the player set it in OptiScaler's
//! own menu). A key the file doesn't have is never added: a different OptiScaler version may
//! have renamed it, so the choice is reported as not applied instead.

use serde::{Deserialize, Serialize};

/// The upscaler OptiScaler uses in place of the game's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Upscaler {
    /// OptiScaler's own default.
    #[default]
    Auto,
    /// FSR 3.1 (FSR 4 on GPUs that have it, with the FSR 4 choice on).
    Fsr,
    /// XeSS.
    Xess,
}

/// The player's choices for one game. Kept in Lodestar's folder, so turning OptiScaler off and
/// on again keeps them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    pub upscaler: Upscaler,
    /// Use FSR 4 where the GPU and Proton allow it.
    pub fsr4: bool,
    /// OptiScaler's own frame generation.
    pub frame_gen: bool,
    /// Keep Steam's overlay (and with it Steam Input) working while frame generation is on.
    pub keep_overlays: bool,
}

impl Default for Choices {
    fn default() -> Self {
        Choices { upscaler: Upscaler::Fsr, fsr4: true, frame_gen: false, keep_overlays: true }
    }
}

/// One key Lodestar sets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub key: &'static str,
    pub value: &'static str,
}

/// The keys behind `c`. `Auto` writes OptiScaler's own `auto`, so switching back really goes
/// back to OptiScaler's choice.
pub fn edits(c: &Choices) -> Vec<Edit> {
    let up = |dx12: &'static str, dx11: &'static str| {
        vec![Edit { key: "Dx12Upscaler", value: dx12 }, Edit { key: "Dx11Upscaler", value: dx11 }]
    };
    let mut v = match c.upscaler {
        Upscaler::Auto => up("auto", "auto"),
        Upscaler::Fsr => up("fsr31", "fsr31_12"),
        Upscaler::Xess => up("xess", "xess"),
    };
    v.push(Edit { key: "Fsr4Update", value: if c.fsr4 { "true" } else { "auto" } });
    v.push(Edit { key: "FGType", value: if c.frame_gen { "optifg" } else { "nofg" } });
    // With frame generation OptiScaler hides overlays, Steam Input's included (the controller
    // stops working in some games): "false" keeps them.
    v.push(Edit { key: "DisableOverlays", value: if c.keep_overlays { "false" } else { "auto" } });
    v
}

/// `text` with each edit applied to the first `key=` line that has it (any section; keys are
/// matched without regard to case, as OptiScaler reads them). Comments, spacing, line endings
/// and every other line stay byte for byte. Returns the new text and the keys the file doesn't
/// have.
pub fn apply(text: &str, edits: &[Edit]) -> (String, Vec<&'static str>) {
    let mut lines: Vec<String> = split_keep_ends(text).map(str::to_string).collect();
    let mut missing = vec![];
    for e in edits {
        let hit = lines.iter_mut().find_map(|l| set_line(l, e.key, e.value).map(|new| (l, new)));
        match hit {
            Some((l, new)) => *l = new,
            None => missing.push(e.key),
        }
    }
    (lines.concat(), missing)
}

/// The value of `key` (first match).
#[cfg(test)]
pub fn get<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    split_keep_ends(text).find_map(|l| {
        let (k, rest) = key_of(l)?;
        k.eq_ignore_ascii_case(key).then(|| value_span(rest).trim())
    })
}

/// Lines with their own endings (`\n` or `\r\n`), the last one possibly without.
fn split_keep_ends(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive('\n')
}

/// `key` and what follows its `=`, for a `key = value` line (not a comment or a section).
fn key_of(line: &str) -> Option<(&str, &str)> {
    let t = line.trim_start();
    if t.starts_with(';') || t.starts_with('#') || t.starts_with('[') {
        return None;
    }
    let (k, rest) = t.split_once('=')?;
    Some((k.trim(), rest))
}

/// The value part of what follows `=`: up to an inline `;` comment or the line ending.
fn value_span(rest: &str) -> &str {
    let end = rest.find([';', '\r', '\n']).unwrap_or(rest.len());
    &rest[..end]
}

/// `line` with `key`'s value replaced, keeping the spaces around it, any inline comment and the
/// line ending. None when the line isn't that key.
fn set_line(line: &str, key: &str, value: &str) -> Option<String> {
    let (k, rest) = key_of(line)?;
    if !k.eq_ignore_ascii_case(key) {
        return None;
    }
    let eq = line.len() - rest.len();
    let span = value_span(rest);
    let lead = span.len() - span.trim_start().len();
    let trail = span.len() - span.trim_end().len();
    let start = eq + lead;
    let end = eq + span.len() - trail;
    // A value made only of spaces: put the new one right after the `=` and spaces.
    let (start, end) = if start > end { (eq + span.len(), eq + span.len()) } else { (start, end) };
    Some(format!("{}{}{}", &line[..start], value, &line[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "; OptiScaler settings\r\n[Upscalers]\r\nDx11Upscaler=auto\r\nDx12Upscaler = auto ; xess, fsr21 …\r\nVulkanUpscaler=auto\r\n\r\n[FrameGen]\r\nFGType=auto\r\n[FSR]\r\n; Fsr4Update=true\r\nFsr4Update=auto\r\n[Hooks]\r\nDisableOverlays=\r\n";

    #[test]
    fn only_the_chosen_values_change() {
        let c = Choices { upscaler: Upscaler::Fsr, fsr4: true, frame_gen: true, keep_overlays: true };
        let (out, missing) = apply(SAMPLE, &edits(&c));
        assert!(missing.is_empty(), "{missing:?}");
        let want = SAMPLE
            .replace("Dx11Upscaler=auto", "Dx11Upscaler=fsr31_12")
            .replace("Dx12Upscaler = auto ;", "Dx12Upscaler = fsr31 ;")
            .replace("FGType=auto", "FGType=optifg")
            .replace("Fsr4Update=auto", "Fsr4Update=true")
            .replace("DisableOverlays=\r\n", "DisableOverlays=false\r\n");
        assert_eq!(out, want);
        assert_eq!(get(&out, "dx12upscaler"), Some("fsr31"));
    }

    #[test]
    fn comments_are_never_edited() {
        let (out, _) = apply(SAMPLE, &[Edit { key: "Fsr4Update", value: "false" }]);
        assert!(out.contains("; Fsr4Update=true\r\nFsr4Update=false\r\n"));
    }

    #[test]
    fn a_key_the_file_lacks_is_reported_not_added() {
        let (out, missing) = apply("[A]\nB=1\n", &[Edit { key: "FGType", value: "optifg" }]);
        assert_eq!(out, "[A]\nB=1\n");
        assert_eq!(missing, ["FGType"]);
    }

    #[test]
    fn applying_twice_changes_nothing_more() {
        let e = edits(&Choices::default());
        let (once, _) = apply(SAMPLE, &e);
        let (twice, _) = apply(&once, &e);
        assert_eq!(once, twice);
    }

    #[test]
    fn a_last_line_without_an_ending_is_kept_that_way() {
        let (out, _) = apply("FGType=auto", &[Edit { key: "FGType", value: "nofg" }]);
        assert_eq!(out, "FGType=nofg");
    }
}
