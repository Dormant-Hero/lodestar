//! How much work an SVG from outside is, told from its text before anything is drawn. A small
//! file can name its own parts again and again (`<use>`, patterns, markers, entities), so that a
//! few lines come to millions of shapes or gigabytes of text. The count errs on the high side:
//! what is refused can still be saved as a PNG and used.

use super::decode::DecodeError;
use roxmltree::{Node, NodeId};
use std::collections::HashMap;

/// The most work ([`Costs::of`]) an SVG may be: about one simple shape each.
const MAX_COST: u64 = 100_000;
/// The deepest its elements may be nested, the ones they name counted in.
pub(super) const MAX_DEPTH: u32 = 128;
/// The most text its own entities (`<!ENTITY …>`) may come to.
const MAX_ENTITY_TEXT: usize = 64 * 1024 * 1024;

/// Whether the SVG `text` is little enough work to draw; [`DecodeError::TooLarge`] when not.
pub(super) fn check(text: &str) -> Result<(), DecodeError> {
    if entity_text(text) > MAX_ENTITY_TEXT {
        return Err(DecodeError::TooLarge);
    }
    let opts = roxmltree::ParsingOptions { allow_dtd: true, nodes_limit: 2 * MAX_COST as u32, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(text, opts).map_err(|e| match e {
        roxmltree::Error::NodesLimitReached => DecodeError::TooLarge,
        e => DecodeError::Decode(e.to_string()),
    })?;
    let css: String = doc
        .descendants()
        .filter(|n| n.tag_name().name() == "style")
        .flat_map(|n| n.descendants().filter(|t| t.is_text()).filter_map(|t| t.text()))
        .collect();
    let mut costs = Costs {
        ids: doc.descendants().filter_map(|n| Some((n.attribute("id")?, n))).collect(),
        rules: rules(&css),
        done: HashMap::new(),
    };
    match costs.of(doc.root_element(), 0) {
        Some(n) if n <= MAX_COST => Ok(()),
        _ => Err(DecodeError::TooLarge),
    }
}

/// At most how much text the entities the file declares come to: each `&` may stand for 255
/// others (the XML reader's limit), each as long as all of them together.
fn entity_text(text: &str) -> usize {
    let declared: usize = text
        .split("<!ENTITY")
        .skip(1)
        .map(|d| {
            let Some(at) = d.find(['"', '\'']) else { return d.len() };
            let quote = &d[at..at + 1];
            d[at + 1..].find(quote).unwrap_or(d.len())
        })
        .sum();
    text.matches('&').count().saturating_mul(256).saturating_mul(declared)
}

/// How an element's property that names another element (`url(#…)`) uses it.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    /// Once: `<use>`, a clip, a mask, a filter.
    Once,
    /// For every shape in the element: what fills or strokes them.
    PerShape,
    /// For every point of every shape in it.
    PerPoint,
}

struct Costs<'a, 'i> {
    ids: HashMap<&'a str, Node<'a, 'i>>,
    rules: Vec<Rule<'a>>,
    /// None while the element is being counted (naming it then is a circle).
    done: HashMap<NodeId, Option<u64>>,
}

impl<'a, 'i> Costs<'a, 'i> {
    /// The work of drawing `n` with all it holds and names. None: a circle, or nested too deep.
    fn of(&mut self, n: Node<'a, 'i>, depth: u32) -> Option<u64> {
        if let Some(d) = self.done.get(&n.id()) {
            return *d;
        }
        if depth > MAX_DEPTH {
            return None;
        }
        self.done.insert(n.id(), None);
        let mut cost = own(n);
        for k in n.children().filter(|k| k.is_element()) {
            cost = cost.saturating_add(self.of(k, depth + 1)?);
        }
        let mut each = 0u64;
        for (how, id) in self.named(n) {
            let Some(&t) = self.ids.get(id) else { continue };
            let one = self.of(t, depth + 1)?;
            match how {
                Use::Once => cost = cost.saturating_add(one),
                // A gradient draws nothing itself, it only has its colours copied.
                _ if t.tag_name().name().ends_with("Gradient") => each = each.saturating_add(one / 16),
                Use::PerShape => each = each.saturating_add(one),
                // `own` counts 100 bytes as one, and a point takes at least two.
                Use::PerPoint => each = each.saturating_add(one.saturating_mul(50)),
            }
        }
        cost = cost.saturating_add(cost.saturating_mul(each));
        self.done.insert(n.id(), Some(cost));
        Some(cost)
    }

    /// The ids `n` names in its attributes, its style and the style rules that may be for it.
    fn named(&self, n: Node<'a, 'i>) -> Vec<(Use, &'a str)> {
        let mut out = vec![];
        for a in n.attributes() {
            match a.name() {
                "href" => out.extend(a.value().trim().strip_prefix('#').map(|id| (Use::Once, id))),
                "style" => out.extend(declared(a.value())),
                name => out.extend(url_ids(name, a.value())),
            }
        }
        for r in self.rules.iter().filter(|r| r.may_match(n)) {
            out.extend(&r.names);
        }
        out
    }
}

/// The work of `n` alone: filters go over every pixel, pictures are decoded, long paths are long.
fn own(n: Node) -> u64 {
    let bytes = |name: &str| n.attribute(name).map_or(0, str::len) as u64;
    match n.tag_name().name() {
        "feMorphology" => 40_000,
        "feTurbulence" => {
            let octaves = n.attribute("numOctaves").map_or(1.0, |v| v.trim().parse().unwrap_or(f64::MAX));
            (octaves.max(1.0) as u64).saturating_mul(5_000)
        }
        "feConvolveMatrix" => 1_000 + bytes("kernelMatrix") * 100,
        f if f.starts_with("fe") => 100,
        "image" => 1_000,
        _ => 1 + n.attributes().map(|a| a.value().len() as u64).sum::<u64>() / 100,
    }
}

/// A style rule that names elements, and those.
struct Rule<'a> {
    selector: &'a str,
    names: Vec<(Use, &'a str)>,
}

impl Rule<'_> {
    /// Whether the rule may be for `n`: its selector has the element's name, id or a class of it,
    /// or something that isn't told apart here.
    fn may_match(&self, n: Node) -> bool {
        let word = |w: &str| {
            self.selector
                .split(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric() && c != '-' && c != '_')
                .any(|s| s == w)
        };
        self.selector.contains(['*', '[', ':', '\\'])
            || word(n.tag_name().name())
            || n.attribute("id").is_some_and(word)
            || n.attribute("class").is_some_and(|c| c.split_whitespace().any(word))
    }
}

fn rules(css: &str) -> Vec<Rule<'_>> {
    css.split('}')
        .filter_map(|r| {
            let (selector, body) = r.rsplit_once('{')?;
            let names = declared(body);
            (!names.is_empty()).then_some(Rule { selector, names })
        })
        .collect()
}

/// The ids named in the style declarations `css`.
fn declared(css: &str) -> Vec<(Use, &str)> {
    css.split(';').filter_map(|d| d.split_once(':')).flat_map(|(name, v)| url_ids(name.trim(), v)).collect()
}

/// The ids the property `name` names as `url(#id)`.
fn url_ids<'a>(name: &str, value: &'a str) -> Vec<(Use, &'a str)> {
    let how = match name {
        // A comment before the name is still in it here.
        n if n.contains("marker") => Use::PerPoint,
        n if n.ends_with("fill") || n.ends_with("stroke") => Use::PerShape,
        _ => Use::Once,
    };
    let quote = |c: char| c.is_whitespace() || c == '"' || c == '\'';
    value
        .split("url(")
        .skip(1)
        .filter_map(|r| {
            let id = r.trim_start_matches(quote).strip_prefix('#')?;
            Some((how, &id[..id.find(|c| c == ')' || quote(c)).unwrap_or(id.len())]))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svg(body: &str) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 64 64">{body}</svg>"#
        )
    }

    fn refused(body: &str) -> bool {
        matches!(check(&svg(body)), Err(DecodeError::TooLarge))
    }

    /// `levels` steps, each made by `step(id, id of the one before)`.
    fn chain(levels: usize, step: impl Fn(&str, &str) -> String) -> String {
        let steps: String = (1..=levels).map(|i| step(&format!("a{i}"), &format!("a{}", i - 1))).collect();
        format!(r#"<defs><rect id="a0" width="9" height="9"/>{steps}</defs>"#)
    }

    /// What drawing programs write is fine: gradients by class, clips, a shadow, a held picture,
    /// Illustrator's entities, a long path.
    #[test]
    fn ordinary_drawings_are_drawn() {
        let shapes =
            r##"<g clip-path="url(#c)"><path class="cls-1" d="M0 0h9v9z"/><use xlink:href="#p"/></g>"##.repeat(500);
        let body = format!(
            r##"<style>.cls-1{{fill:url(#g);}} .cls-2{{filter:url('#f')}}</style>
            <defs><linearGradient id="g"><stop offset="0"/><stop offset="1"/></linearGradient>
            <clipPath id="c"><rect width="64" height="64"/></clipPath><path id="p" d="M1 1h5v5z"/>
            <filter id="f"><feGaussianBlur stdDeviation="2"/><feOffset dy="1"/><feMerge><feMergeNode/></feMerge></filter></defs>
            <g class="cls-2">{shapes}<path d="M0 0{}"/><image width="9" height="9" href="data:image/png;base64,{}"/></g>"##,
            "l1 1".repeat(100_000),
            "A".repeat(5_000_000),
        );
        check(&svg(&body)).unwrap();
        let ai = r#"<!DOCTYPE svg [<!ENTITY ns_svg "http://www.w3.org/2000/svg"><!ENTITY ns_ai "http://ns.adobe.com/AdobeIllustrator/10.0/">]>
            <svg xmlns="&ns_svg;" xmlns:i="&ns_ai;"><rect width="9" height="9"/></svg>"#;
        check(ai).unwrap();
    }

    /// Parts that name each other in a chain, doubling (or more) at each step, by every way there
    /// is to name one.
    #[test]
    fn chains_that_grow_are_refused() {
        let twice =
            |id: &str, was: &str| format!(r##"<g id="{id}"><use href="#{was}"/><use xlink:href="#{was}"/></g>"##);
        assert!(refused(&chain(30, twice)));
        assert!(!refused(&chain(5, twice)));
        for (what, how) in [
            ("attribute", r#"fill="url(#ID)""#),
            ("style", r#"style="stroke : url( '#ID' )""#),
            ("class", r#"class="x ID""#),
            ("clip", r#"clip-path="url(#ID)""#),
        ] {
            let rules: String = (0..30).map(|i| format!(".a{i} {{ fill: url(\"#a{i}\") }}")).collect();
            let by = |id: &str, was: &str| {
                let shape = format!("<rect width='9' height='9' {}/>", how.replace("ID", was));
                format!(r#"<pattern id="{id}" width="1" height="1">{}</pattern>"#, shape.repeat(3))
            };
            assert!(refused(&format!("<style>{rules}</style>{}", chain(30, by))), "{what}");
        }
    }

    /// A fill or a marker set on a group counts for every shape in it, a marker for every point.
    #[test]
    fn what_a_group_hands_down_counts_for_each_shape() {
        let marks = "<path d='M0 0h1'/>".repeat(400);
        let shapes = "<rect width='1' height='1'/>".repeat(400);
        assert!(refused(&format!(r#"<pattern id="p">{marks}</pattern><g fill="url(#p)">{shapes}</g>"#)));
        let long = format!("<path d='M0 0{}'/>", "h1".repeat(20_000));
        assert!(refused(&format!(r#"<marker id="m">{shapes}</marker><g marker-mid="url(#m)">{long}</g>"#)));
        assert!(!refused(&format!(r#"<marker id="m"><path d="M0 0h1"/></marker><g marker-mid="url(#m)">{long}</g>"#)));
    }

    /// Naming itself, nesting without end, slow filters, too many parts: refused.
    #[test]
    fn endless_and_slow_drawings_are_refused() {
        assert!(refused(r##"<g id="a"><use href="#a"/></g>"##));
        assert!(refused(&format!("{}{}", "<g>".repeat(50_000), "</g>".repeat(50_000))));
        assert!(refused(r#"<filter id="f"><feTurbulence numOctaves="1e9"/></filter>"#));
        assert!(refused(&r#"<feMorphology radius="99"/>"#.repeat(3)));
        assert!(refused(&"<g/>".repeat(300_000)));
        assert!(matches!(check("<svg"), Err(DecodeError::Decode(_))));
    }

    /// Entities that come to gigabytes of text are refused before they are read.
    #[test]
    fn entities_that_grow_are_refused() {
        let long = "x".repeat(100_000);
        let named = "&e;".repeat(100_000);
        for quote in ['"', '\''] {
            let text = format!("<!DOCTYPE svg [<!ENTITY e {quote}{long}{quote}>]><svg a=\"{named}\"/>");
            assert!(matches!(check(&text), Err(DecodeError::TooLarge)));
        }
    }
}
