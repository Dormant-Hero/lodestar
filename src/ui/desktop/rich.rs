//! Draws a rich description (`metadata::rich`) on the game page and in the details panel:
//! headings, paragraphs with bold, italic and links, lists, rules, pictures and clips. Pictures
//! and clips are files the metadata worker downloaded (`metadata::rich::media`); a picture that
//! isn't there shows its caption instead, a clip its still. Clips play in place, silently and
//! looping like the store's, only while on screen (`media::video` caps how many decode at once).
//! A description is parsed once per game (`Doc`), never per frame.

use crate::images::{ImageCache, ImgSize};
use crate::media::video::Videos;
use crate::metadata::rich::{self, Block, Span, media};
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, CursorIcon, FontFamily, FontId, RichText, Sense, Stroke, Ui, vec2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A description ready to draw: its blocks, and the file each picture's address stands for.
pub(super) struct Doc {
    blocks: Vec<Block>,
    files: HashMap<String, PathBuf>,
    /// The downloaded clip of each clip address.
    clips: HashMap<String, PathBuf>,
    /// A picture or clip isn't on disk and didn't fail lately: the description is worth fetching
    /// again.
    pub(super) media_missing: bool,
}

impl Doc {
    pub(super) fn new(md: &str, art_dir: &Path) -> Doc {
        let mut blocks = rich::parse(md);
        // The converter keeps only links to the store's own pages; checked again here, as the
        // stored text is only as safe as the version that wrote it.
        for b in &mut blocks {
            if let Block::Heading(_, spans) | Block::Para(spans) | Block::Bullet(spans) = b {
                for s in spans.iter_mut() {
                    if let Span::Link { text, url, .. } = s
                        && !rich::link_allowed(url)
                    {
                        *s = Span::Text(std::mem::take(text));
                    }
                }
            }
        }
        let dir = media::dir(art_dir);
        let urls = rich::picture_urls(&blocks);
        let clip_urls = rich::clip_urls(&blocks);
        let media_missing = urls.iter().take(media::MAX_PICTURES).any(|u| media::wanted(&dir, u))
            || media::clips_wanted() && clip_urls.iter().take(media::MAX_CLIPS).any(|u| media::clip_wanted(&dir, u));
        let files = urls.into_iter().filter_map(|u| Some((u.to_string(), media::picture(&dir, u)?))).collect();
        let clips = clip_urls.into_iter().filter_map(|u| Some((u.to_string(), media::clip(&dir, u)?))).collect();
        Doc { blocks, files, clips, media_missing }
    }
}

/// Text sizes and colours, from the desktop theme (the same as the plain description's).
pub(super) struct Look {
    pub text_pt: f32,
    pub line_h: f32,
    pub heading_pt: f32,
    pub text: Color32,
    pub dim: Color32,
    pub link: Color32,
    pub bold: FontFamily,
}

/// Widest a picture is drawn, in points (store pictures are made for a ~600 px column).
const MAX_PICTURE_W: f32 = 760.0;

/// Draw `doc`. Returns the address of a link the user clicked (the caller opens it).
pub(super) fn show(
    ui: &mut Ui,
    doc: &Doc,
    images: &mut ImageCache,
    videos: &mut Videos,
    look: &Look,
) -> Option<String> {
    let mut clicked = None;
    let gap = look.line_h * 0.45;
    for (i, block) in doc.blocks.iter().enumerate() {
        // A list's items sit close together; other blocks a half line apart.
        let in_list = i > 0 && matches!((&doc.blocks[i - 1], block), (Block::Bullet(_), Block::Bullet(_)));
        if i > 0 {
            ui.add_space(if in_list { 2.0 } else { gap });
        }
        match block {
            Block::Heading(level, spans) => {
                let size = look.heading_pt * if *level <= 1 { 1.15 } else { 1.0 };
                if i > 0 {
                    ui.add_space(gap);
                }
                clicked = text(ui, spans, size, size * 1.3, look, true).or(clicked);
            }
            Block::Para(spans) => clicked = text(ui, spans, look.text_pt, look.line_h, look, false).or(clicked),
            Block::Bullet(spans) => {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_sized(
                        vec2(look.text_pt * 1.2, look.line_h),
                        egui::Label::new(RichText::new("\u{2022}").size(look.text_pt).color(look.text)),
                    );
                    clicked = text(ui, spans, look.text_pt, look.line_h, look, false).or(clicked.take());
                });
            }
            Block::Image { alt, url } => picture(ui, doc.files.get(url), alt, images, look),
            Block::Video { poster, url } => clip(ui, doc.files.get(poster), doc.clips.get(url), images, videos, look),
            Block::Rule => {
                // A plain separator is too faint on a game page's background.
                let w = ui.available_width().min(MAX_PICTURE_W);
                let (rect, _) = ui.allocate_exact_size(vec2(w, look.line_h * 0.5), Sense::hover());
                ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, look.dim.gamma_multiply(0.7)));
            }
        }
    }
    clicked
}

/// One paragraph, heading or list item, wrapped to the width there is. Its links are coloured
/// and underlined; the address of the one clicked is returned.
fn text(ui: &mut Ui, spans: &[Span], size: f32, line_h: f32, look: &Look, heading: bool) -> Option<String> {
    let regular = if heading { FontId::new(size, look.bold.clone()) } else { FontId::proportional(size) };
    let mut job =
        LayoutJob { wrap: egui::text::TextWrapping::wrap_at_width(ui.available_width()), ..Default::default() };
    // Each link's characters (not bytes: the galley counts characters) and address.
    let mut links: Vec<(std::ops::Range<usize>, &str)> = vec![];
    let mut chars = 0;
    let mut after_italic = false;
    for span in spans {
        let mut format =
            TextFormat { font_id: regular.clone(), color: look.text, line_height: Some(line_h), ..Default::default() };
        let t = match span {
            Span::Text(t) => t,
            Span::Bold(t) => {
                format.font_id = FontId::new(size, look.bold.clone());
                t
            }
            Span::Italic(t) => {
                format.italics = true;
                t
            }
            Span::Link { text, url, bold } => {
                if *bold {
                    format.font_id = FontId::new(size, look.bold.clone());
                }
                format.color = look.link;
                format.underline = Stroke::new(1.0, look.link);
                let n = text.chars().count();
                links.push((chars..chars + n, url));
                text
            }
        };
        chars += t.chars().count();
        // Slanted letters lean into the space after them: the next piece moves over a little.
        let lead = if after_italic { size * 0.15 } else { 0.0 };
        after_italic = format.italics;
        job.append(t, lead, format);
    }
    let galley = ui.painter().layout_job(job);
    let sense = if links.is_empty() { Sense::hover() } else { Sense::click() };
    let (rect, response) = ui.allocate_exact_size(galley.size(), sense);
    let over = response.hover_pos().and_then(|p| {
        let at = galley.cursor_from_pos(p - rect.min).index.0;
        links.iter().find(|(r, _)| r.contains(&at)).map(|(_, u)| *u)
    });
    ui.painter().galley(rect.min, galley, look.text);
    let url = over?;
    let response = response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(url);
    response.clicked().then(|| url.to_string())
}

/// A picture as wide as the column (at most its own size and `MAX_PICTURE_W`). Not downloaded
/// (or not decoded yet): its caption, if it has one.
fn picture(ui: &mut Ui, file: Option<&PathBuf>, alt: &str, images: &mut ImageCache, look: &Look) {
    let Some(tex) = file.and_then(|f| images.get(f, ImgSize::Medium)) else {
        if !alt.is_empty() {
            ui.label(RichText::new(alt).size(look.text_pt).color(look.dim));
        }
        return;
    };
    let natural = tex.size_vec2();
    let w = ui.available_width().min(MAX_PICTURE_W).min(natural.x).max(1.0);
    let size = natural * (w / natural.x.max(1.0));
    ui.add(egui::Image::new(&tex).fit_to_exact_size(size).corner_radius(6.0));
}

/// A clip: its newest frame while it plays, else its still picture. Without a still it is a
/// dark 16:9 box until the first frame arrives; with neither still nor clip, nothing.
fn clip(
    ui: &mut Ui,
    still: Option<&PathBuf>,
    file: Option<&PathBuf>,
    images: &mut ImageCache,
    videos: &mut Videos,
    look: &Look,
) {
    let tex = still.and_then(|f| images.get(f, ImgSize::Medium));
    if tex.is_none() && file.is_none() {
        return;
    }
    let column = ui.available_width().clamp(1.0, MAX_PICTURE_W);
    let size = match &tex {
        Some(t) => {
            let natural = t.size_vec2();
            natural * (column.min(natural.x) / natural.x.max(1.0))
        }
        None => vec2(column, column * 9.0 / 16.0),
    };
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    // Played only while on screen, and not when the desktop asks for no animations.
    let frame =
        file.filter(|_| ui.is_rect_visible(rect) && !crate::theme::render::desktop_reduces_motion()).and_then(|f| {
            let ppp = ui.ctx().pixels_per_point();
            videos.frame(ui.ctx(), f, [rect.width() * ppp, rect.height() * ppp])
        });
    match frame.or(tex) {
        Some(t) => egui::Image::new(&t).fit_to_exact_size(rect.size()).corner_radius(6.0).paint_at(ui, rect),
        None => {
            ui.painter().rect_filled(rect, 6.0, look.dim.gamma_multiply(0.25));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page checks stored links again (a foreign one becomes text), and knows when a picture
    /// is worth fetching again.
    #[test]
    fn stored_text_is_checked_again() {
        let tmp = tempfile::tempdir().unwrap();
        let store = "https://store.steampowered.com/app/1";
        let pic = "https://shared.akamai.steamstatic.com/a/p.png?t=1";
        let md = format!("[x](https://example.com/) [y]({store})\n\n![]({pic})");
        let doc = Doc::new(&md, tmp.path());
        assert_eq!(
            doc.blocks[0],
            Block::Para(vec![
                Span::Text("x".into()),
                Span::Text(" ".into()),
                Span::Link { text: "y".into(), url: store.into(), bold: false },
            ])
        );
        assert!(doc.media_missing && doc.files.is_empty(), "the picture isn't there");
        let dir = media::dir(tmp.path());
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(format!("{}.png", media::cache_stem(pic)));
        std::fs::write(&file, b"\x89PNG\r\n\x1a\n").unwrap();
        let doc = Doc::new(&md, tmp.path());
        assert!(!doc.media_missing && doc.files.get(pic) == Some(&file), "downloaded");
        std::fs::remove_file(&file).unwrap();
        media::mark_failed(&dir, &media::cache_stem(pic));
        assert!(!Doc::new(&md, tmp.path()).media_missing, "failed lately: not asked again");
    }
}
