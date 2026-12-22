//! Drawing single elements: images, text, chips and ratings.

use super::*;

/// The least room, in points each way, a placeholder is drawn in.
pub(super) const PLACEHOLDER_ROOM: f32 = 2.0;
/// The least room, in points each way, a fallback text is drawn in.
pub(super) const FALLBACK_ROOM: f32 = 8.0;

/// Whether the box of `common` has `room` points each way, judged on the size it is made at and
/// not on its rect's: a rect keeps two corners, and the side between them can come out a
/// rounding step off that size, in one place and not the next.
fn has_room(f: &Frame, common: &Common, room: f32) -> bool {
    common.size[0] * f.sw() >= room && common.size[1] * f.sh() >= room
}

/// Drawn icon in front of a chip (fonts lack these glyphs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ChipIcon {
    Gamepad,
    Deck(crate::model::DeckRating),
    /// A dot in the ProtonDB tier's colour.
    ProtonDb([u8; 3]),
    /// Not an icon: a thin bar under the chip's text, this far along (achievements, 0..1).
    Progress(f32),
}

/// Room a progress chip adds under its text: (bar height, gap above it).
pub(super) fn progress_room(px: f32) -> (f32, f32) {
    ((px * 0.15).max(2.0).round(), (px * 0.2).round())
}

/// The size of a row of chips as `draw_chips` lays it out at `px`: the pills side by side,
/// spaced as on a background (`on_pills`) or as plain text, `pad` inside each, as tall as the
/// tallest with the room a progress bar takes.
pub(super) fn chips_size(
    painter: &Painter,
    parts: &[(String, Option<ChipIcon>)],
    family: egui::FontFamily,
    px: f32,
    style: &TextStyle,
    on_pills: bool,
    pad: Vec2,
) -> Vec2 {
    let st = TextStyle { align: Align::Left, ..style.clone() };
    let icon_w = px * 1.25 + px * 0.4;
    let gap = if on_pills { px * 0.5 } else { px * 1.1 };
    let mut total = 0.0f32;
    let mut h = 0.0f32;
    for (i, (p, icon)) in parts.iter().enumerate() {
        let g = layout(painter, p, family.clone(), px, Color32::WHITE, &st, None, None);
        let room = match icon {
            Some(ChipIcon::Progress(_)) | None => 0.0,
            Some(_) => icon_w,
        };
        total += g.size().x + room + pad.x * 2.0 + if i > 0 { gap } else { 0.0 };
        h = h.max(g.size().y);
    }
    if parts.iter().any(|(_, i)| matches!(i, Some(ChipIcon::Progress(_)))) {
        let (bar_h, bar_gap) = progress_room(px);
        h += bar_h + bar_gap;
    }
    vec2(total, h + pad.y * 2.0)
}

impl Renderer {
    /// First usable image among `tpl` + `fallbacks` for this binder.
    pub(super) fn pick_image(
        &mut self,
        theme: &Theme,
        images: &mut ImageCache,
        b: &Binder,
        tpl: &str,
        fallbacks: &[String],
        size: ImgSize,
    ) -> Option<PathBuf> {
        self.pick_image_adjusted(theme, images, b, tpl, fallbacks, size, Adjust::NONE)
    }

    /// `pick_image` for pictures drawn with a colour adjustment (a candidate that failed to
    /// load with it is skipped).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pick_image_adjusted(
        &mut self,
        theme: &Theme,
        images: &mut ImageCache,
        b: &Binder,
        tpl: &str,
        fallbacks: &[String],
        size: ImgSize,
        adjust: Adjust,
    ) -> Option<PathBuf> {
        self.pick_image_by(theme, images, b, tpl, fallbacks, size, &|_| adjust)
    }

    /// `pick_image_adjusted` with the change each candidate would be loaded with.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pick_image_by(
        &mut self,
        theme: &Theme,
        images: &mut ImageCache,
        b: &Binder,
        tpl: &str,
        fallbacks: &[String],
        size: ImgSize,
        adjust: &dyn Fn(&Path) -> Adjust,
    ) -> Option<PathBuf> {
        let mut cands = std::mem::take(&mut self.candidates);
        let mut found = None;
        for entry in std::iter::once(tpl).chain(fallbacks.iter().map(String::as_str)) {
            let t = super::expr::template(entry);
            cands.clear();
            b.candidates(&t, &mut cands);
            found = cands
                .iter()
                .filter_map(|c| self.candidate_path(theme, t.stored(), c))
                .find(|p| !images.is_failed_adjusted(p, size, adjust(p)));
            if found.is_some() {
                break;
            }
        }
        self.candidates = cands;
        found
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_image(
        &mut self,
        f: &mut Frame,
        idx: usize,
        common: &Common,
        path: &str,
        fallbacks: &[String],
        fit: Fit,
        tint: Option<&Brush>,
        tile: bool,
        corner_radius: f32,
        overlay: Option<&Brush>,
        extra: ImageExtra,
    ) {
        let common = &*self.look_switches(common);
        let sh = f.sh();
        let size = super::prefetch::image_size(common, f.sw(), sh, f.ppp);
        let b = f.base;
        // A game's background placement for elements bound to its background (Arrange mode).
        let crop_of = |c: &Path| b.image_crop(path, fallbacks, c);
        let (sw, ppp) = (f.sw(), f.ppp);
        let adjust_of = |c: &Path| super::prefetch::image_adjust(common, fit, sw, sh, ppp, crop_of(c));
        let chosen = self.pick_image_by(f.theme, f.images, &b, path, fallbacks, size, &adjust_of);
        let crop = chosen.as_deref().and_then(crop_of);
        let adjust = super::prefetch::image_adjust(common, fit, sw, sh, ppp, crop);
        let bound =
            std::iter::once(path).chain(fallbacks.iter().map(String::as_str)).any(|p| super::expr::template(p).bound());
        let fade_secs = f64::from(common.fade_ms.unwrap_or(if bound { 250 } else { 0 })) / 1000.0;
        let now = f.now;
        let tex = chosen.as_deref().and_then(|p| f.images.get_blurred(p, size, adjust));
        let (prev, t, ready) = self.state(f.scene.kind, idx).fade.step(&chosen, crop, tex.is_some(), now, fade_secs);
        // The picture fading out is drawn as it was shown: with its own game's placement and the
        // blur made for it.
        let prev_crop = prev.as_ref().and_then(|(_, c)| *c);
        let prev_tex = prev.and_then(|(p, c)| {
            f.images.get_blurred(&p, size, super::prefetch::image_adjust(common, fit, sw, sh, ppp, c))
        });
        // While the new picture is still decoding nothing moves (the image cache repaints
        // when it is ready); once it is, the cross-fade animates.
        if prev_tex.is_some() && t < 1.0 && ready {
            f.out.animating = true;
        }
        let opaque = common.blur.get() > 0.0 || fit == Fit::Cover || fit == Fit::Stretch;
        // After the look switches: "Darken the background" off brings a full-screen picture to
        // full strength, not back from under the game's video.
        let alpha = common.opacity.get() * extra.shows;
        // A tint changing across the picture (two colours along an axis); else its first colour.
        let changing = tint.and_then(Brush::gradient).and_then(Gradient::two_colours);
        let tint = tint.map_or(Color32::WHITE, |b| b.first().to_egui());
        let ease = |x: f32| x * x * (3.0 - 2.0 * x);
        let te = ease(t);
        let mut drew_any = false;
        let paint = |f: &mut Frame, tex: &TextureHandle, a: f32, crop: Option<crate::model::BackgroundPlacement>| {
            let natural = tex.size_vec2() / f.ppp;
            let rect = f.bleed(Self::elem_rect(f, common, natural));
            if tile && (common.size[0] <= 0.0 || common.size[1] <= 0.0) {
                // A tiled picture fills its box: without one (a theme that sizes it only in
                // some layouts) there is nothing to fill.
                return rect;
            }
            if common.blur.get() > 0.0 && adjust.pre_blurred() {
                // Blurred when it was decoded: one picture, as opaque as the taps made it.
                paint_pre_blurred(&f.painter, rect, tex, fit, tint, a, crop);
                return rect;
            }
            let tint = fade(tint, a);
            if common.blur.get() > 0.0 {
                paint_blurred(&f.painter, rect, tex, fit, tint, common.blur.get() * sh, crop);
            } else if tile {
                let vertices = paint_tiled(&f.painter, rect, tex, natural, tint);
                f.base.charge(vertices * reading::VERTEX);
            } else if let Some(([from, to], horizontal)) = changing {
                return paint_image_tinted(
                    &f.painter,
                    rect,
                    tex,
                    fit,
                    [fade(from.to_egui(), a), fade(to.to_egui(), a)],
                    horizontal,
                    common.rotation,
                    Vec2::from(common.origin),
                    crop,
                );
            } else if let Some(mask) = common.mask {
                return paint_image_masked(&f.painter, rect, tex, fit, tint, mask, Vec2::from(common.origin), crop);
            } else {
                return paint_image_aligned(
                    &f.painter,
                    rect,
                    tex,
                    fit,
                    tint,
                    corner_radius * sh,
                    common.rotation,
                    Vec2::from(common.origin),
                    crop,
                );
            }
            rect
        };
        if common.placeholder
            && chosen.is_none()
            && let Some(g) = b.game
        {
            Self::paint_placeholder(f, common, g);
        }
        if chosen.is_none()
            && let Some(tpl) = extra.fallback_text.filter(|t| !t.trim().is_empty())
        {
            let text = b.resolve(tpl, false).trim().to_string();
            if !text.is_empty() {
                Self::paint_fallback_text(f, common, &text, extra.fallback_style);
            }
        }
        let mut last_rect = None;
        if let Some(pt) = &prev_tex
            && t < 1.0
        {
            let a = if opaque { alpha } else { alpha * (1.0 - te) };
            last_rect = Some(paint(f, pt, a, prev_crop));
            drew_any = true;
        }
        if let Some(tx) = &tex {
            // Fade in when replacing a picture, or on first appearance when fading is on.
            let a = if (prev_tex.is_some() && t < 1.0) || fade_secs > 0.0 { alpha * te } else { alpha };
            last_rect = Some(paint(f, tx, a, crop));
            drew_any = true;
            if t < 1.0 {
                f.out.animating = true;
            }
        }
        if let (true, Some(r), Some(o)) = (drew_any, last_rect, overlay) {
            let rad = corner_radius * sh;
            match o {
                Brush::Gradient(g) => match g.two_colours() {
                    Some(([g0, g1], horizontal)) => gradient_rect(
                        &f.painter,
                        r,
                        rad,
                        [fade(g0.to_egui(), alpha), fade(g1.to_egui(), alpha)],
                        horizontal,
                    ),
                    // More stops, an angle, radial: the mesh, cached per size.
                    None => {
                        let vertices = self.gradients.paint(&f.painter, r, [rad; 4], g, alpha);
                        f.base.charge(vertices * reading::VERTEX);
                    }
                },
                Brush::Solid(c) => {
                    f.painter.rect_filled(r, cr(rad), fade(c.get().to_egui(), alpha));
                }
            }
        }
    }

    /// The player hid blurred pictures ("Blurred backgrounds: Hidden") and this is one.
    pub(super) fn hides(&self, common: &Common) -> bool {
        self.opts.hide_blurred && common.blur.get() > 0.0
    }

    /// `common` with the user's look switches applied: full-screen pictures at full strength.
    fn look_switches<'c>(&self, common: &'c Common) -> std::borrow::Cow<'c, Common> {
        let full_screen = common.size[0] >= 0.95 && common.size[1] >= 0.95;
        if self.opts.darken_background || !full_screen {
            return std::borrow::Cow::Borrowed(common);
        }
        let mut c = common.clone();
        c.opacity.set(1.0);
        std::borrow::Cow::Owned(c)
    }

    /// `Image::fallback_text`: the text, in the theme's font, as large as fits the image's box
    /// on one line (two for long names), centred like a logo would be.
    fn paint_fallback_text(f: &mut Frame, common: &Common, text: &str, style: Option<&TextStyle>) {
        let rect = Self::elem_rect(f, common, Vec2::ZERO);
        if !has_room(f, common, FALLBACK_ROOM) {
            return;
        }
        let sh = f.sh();
        let mut st = style
            .cloned()
            .unwrap_or_else(|| TextStyle { color: Ref::new(f.theme.file.palette.text), ..Default::default() });
        st.align = Align::Center;
        st.line_spacing.set(st.line_spacing.get().min(1.1));
        let fam = f.fonts.family(f.theme, st.font.as_deref());
        let color = fade(st.color.get().to_egui(), common.opacity.get());
        let inner = rect.shrink2(vec2(rect.width() * 0.04, rect.height() * 0.06));
        // The theme's size when it set one, else what fills the box; never wider than the box.
        let wanted = if style.is_some_and(|s| s.font_size.get() > 0.0) {
            (st.font_size.get() * sh * f.ts).min(inner.height() * 0.8)
        } else {
            inner.height() * 0.5
        };
        // At most a fifth of a screen; a desktop part's frame is only as tall as the picture.
        let most = if f.base.desk.is_some() { inner.height() } else { sh * 0.2 };
        // In a desktop part in steps of two points, so tiles without a picture share a few sizes
        // rather than each have its own (letters.rs).
        let step = |px: f32| if f.base.desk.is_some() { (px / 2.0).floor() * 2.0 } else { px };
        let mut px = step(wanted.clamp(6.0, most.max(6.0)));
        if !f.letters_fit(text, &st, px) {
            return;
        }
        let longest = text
            .split_whitespace()
            .map(|w| layout(&f.painter, w, fam.clone(), px, color, &st, None, None).size().x)
            .fold(0.0f32, f32::max);
        px = step(word_fit_px(px, longest, inner.width()).max(6.0));
        if !f.letters_fit(text, &st, px) {
            return;
        }
        let rows = if line_height(px, st.line_spacing.get()) * 2.0 <= inner.height() { 2 } else { 1 };
        let g = layout(&f.painter, text, fam, px, color, &st, Some(inner.width()), Some(rows));
        let pos = galley_pos(inner, &g, Align::Center, VAlign::Center);
        paint_galley(&f.painter, pos, &g, color, st.shadow_color().map(|c| c.to_egui()), common.rotation);
    }

    /// The stand-in for a game without the artwork an image asks for (`Common::placeholder`):
    /// a wash in its console's / store's colour with the console's outline, fading out where the
    /// image's mask would fade the picture.
    fn paint_placeholder(f: &mut Frame, common: &Common, g: &Game) {
        let own = Self::elem_rect(f, common, Vec2::ZERO);
        if !has_room(f, common, PLACEHOLDER_ROOM) {
            return;
        }
        let rect = f.bleed(own);
        let tint = placeholder_tint(g);
        let a = common.opacity.get();
        let fades_left = common.mask.is_some_and(|m| m[0] > 0.0);
        if fades_left {
            gradient_rect(&f.painter, rect, 0.0, [fade(tint, 0.0), fade(tint, 0.5 * a)], true);
        } else {
            gradient_rect(&f.painter, rect, 0.0, [fade(tint, 0.55 * a), fade(tint, 0.3 * a)], false);
        }
        let side = rect.height().min(rect.width()) * 0.4;
        let c = pos2(rect.right() - rect.width() * 0.3, rect.center().y - rect.height() * 0.06);
        crate::ui::platform_icons::paint(
            &f.painter,
            Rect::from_center_size(c, vec2(side, side)),
            crate::ui::platform_icons::game_shape(g),
            fade(Color32::WHITE, 0.12 * a),
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_text(
        &mut self,
        f: &mut Frame,
        key: (ViewKind, usize),
        common: &Common,
        text: &str,
        style: &TextStyle,
        background: Option<Color>,
        wrap: bool,
        max_lines: Option<u32>,
        scroll: bool,
    ) {
        let (sw, sh) = (f.sw(), f.sh());
        let px = (style.font_size.get() * sh * f.ts).max(4.0);
        if !f.letters_fit(text, style, px) {
            return;
        }
        let pad = common.padding.as_ref().map(|p| vec2(p.left.get() * sh, p.top.get() * sh)).unwrap_or(Vec2::ZERO);
        let family = f.fonts.family(f.theme, style.font.as_deref());
        let color = fade(style.color.get().to_egui(), common.opacity.get());
        let box_w = common.size[0] * sw;
        let box_h = common.size[1] * sh;
        let line_h = line_height(px, style.line_spacing.get());
        let (wrap_w, rows) = if box_w > 0.0 {
            let inner = (box_w - pad.x * 2.0).max(1.0);
            if wrap || max_lines.is_some_and(|m| m > 1) {
                let fit_rows = if box_h > 0.0 && !scroll {
                    Some(((box_h - pad.y * 2.0) / line_h).floor().max(1.0) as u32)
                } else {
                    None
                };
                let rows = match (max_lines, fit_rows) {
                    (Some(m), Some(fr)) => Some(m.min(fr)),
                    (Some(m), None) => Some(m),
                    (None, fr) => fr,
                };
                (Some(inner), rows)
            } else {
                (Some(inner), Some(1))
            }
        } else {
            (None, None)
        };
        let galley = layout(&f.painter, text, family, px, color, style, wrap_w, rows);
        let natural = galley.size() + pad * 2.0;
        let rect = Self::text_rect(f, common, natural);
        if let Some(bg) = background {
            let rad = common.radius().unwrap_or(0.0) * sh;
            f.painter.rect_filled(rect, cr(rad), fade(bg.to_egui(), common.opacity.get()));
        }
        let inner = rect.shrink2(pad);
        let shadow = style.shadow_color().map(|c| fade(c.to_egui(), common.opacity.get()));
        let overflow = galley.size().y - inner.height();
        if scroll && wrap && box_h > 0.0 && overflow > 1.0 {
            // Auto-scroll: wait, scroll down slowly, hold, fade back to the top.
            let mut h = std::collections::hash_map::DefaultHasher::new();
            text.hash(&mut h);
            let th = h.finish();
            let now = f.now;
            let st = self.state(key.0, key.1);
            let start = match st.text {
                Some((hh, s)) if hh == th => s,
                _ => {
                    st.text = Some((th, now));
                    now
                }
            };
            let speed = (px * 0.9) as f64;
            let (wait, hold, back) = (3.0, 3.0, 0.6);
            let scroll_t = overflow as f64 / speed;
            let cycle = wait + scroll_t + hold + back;
            let elapsed = now - start;
            let ctx = f.painter.ctx().clone();
            let after = |secs: f64| {
                // NaN or infinite (a theme's odd sizes) would panic in `from_secs_f64`.
                let secs = if secs.is_nan() { 0.01 } else { secs.clamp(0.01, 3600.0) };
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(secs))
            };
            let (offset, alpha) = if elapsed >= cycle * SCROLL_CYCLES {
                // Done: rest at the top (fading in after the last cycle), no more frames.
                let fade_in = ((elapsed - cycle * SCROLL_CYCLES) / 0.4).min(1.0) as f32;
                if fade_in < 1.0 {
                    f.out.animating = true;
                }
                (0.0, fade_in)
            } else {
                let t = elapsed % cycle;
                if t < wait {
                    after(wait - t);
                    let fade_in = if elapsed > cycle { (t / 0.4).min(1.0) as f32 } else { 1.0 };
                    if fade_in < 1.0 {
                        f.out.animating = true;
                    }
                    (0.0, fade_in)
                } else if t < wait + scroll_t {
                    // Slow scroll: one frame per physical pixel of movement, not one per vsync.
                    let ppp = f.ppp.max(0.5) as f64;
                    after(1.0 / (speed * ppp));
                    let off = (t - wait) * speed;
                    (((off * ppp).round() / ppp) as f32, 1.0)
                } else if t < wait + scroll_t + hold {
                    after(wait + scroll_t + hold - t);
                    (overflow, 1.0)
                } else {
                    f.out.animating = true;
                    (overflow, (1.0 - (t - wait - scroll_t - hold) / back).clamp(0.0, 1.0) as f32)
                }
            };
            let p = f.painter.with_clip_rect(inner);
            let pos = galley_pos(inner, &galley, style.align, VAlign::Top) - vec2(0.0, offset);
            let c = fade(color, alpha);
            paint_galley(&p, pos, &galley, c, shadow.map(|s| fade(s, alpha)), 0.0);
            return;
        }
        let pos = galley_pos(inner, &galley, style.align, style.valign);
        if common.rotation != 0.0 {
            let pivot = rect.min + rect.size() * Vec2::from(common.rotation_origin);
            let p = rotate_around(pos, pivot, common.rotation);
            paint_galley(&f.painter, p, &galley, color, shadow, common.rotation);
        } else {
            paint_galley(&f.painter, pos, &galley, color, shadow, 0.0);
        }
    }

    /// "|"-separated parts drawn as pills flowing left to right (or right to left for
    /// right-aligned text). `pos`/`origin` place the whole row.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_chips(
        &mut self,
        f: &mut Frame,
        common: &Common,
        parts: &[(String, Option<ChipIcon>)],
        style: &TextStyle,
        background: Option<Color>,
        px: f32,
        pad: Vec2,
        family: egui::FontFamily,
        color: Color32,
    ) {
        let sh = f.sh();
        // Room an icon takes in front of its chip's text.
        let icon_w = px * 1.25;
        let icon_gap = px * 0.4;
        let icon_room = |i: &Option<ChipIcon>| match i {
            Some(ChipIcon::Progress(_)) | None => 0.0,
            Some(_) => icon_w + icon_gap,
        };
        // A progress chip makes the row a little taller (only while it is there).
        let (bar_h, bar_gap) = progress_room(px);
        let extra =
            if parts.iter().any(|(_, i)| matches!(i, Some(ChipIcon::Progress(_)))) { bar_h + bar_gap } else { 0.0 };
        let galleys: Vec<_> = parts
            .iter()
            .map(|(p, _)| {
                layout(
                    &f.painter,
                    p,
                    family.clone(),
                    px,
                    color,
                    &TextStyle { align: Align::Left, ..style.clone() },
                    None,
                    None,
                )
            })
            .collect();
        let gap = if background.is_some() { px * 0.5 } else { px * 1.1 };
        let h = galleys.iter().map(|g| g.size().y).fold(0.0, f32::max) + pad.y * 2.0 + extra;
        let total: f32 =
            galleys.iter().zip(parts).map(|(g, (_, i))| g.size().x + icon_room(i) + pad.x * 2.0).sum::<f32>()
                + gap * (galleys.len() - 1) as f32;
        let max_w = if common.size[0] > 0.0 { common.size[0] * f.sw() } else { f32::INFINITY };
        let row = Self::text_rect(f, common, vec2(total.min(max_w), h));
        let rad = common.radius().map(|r| r * sh).unwrap_or(h / 2.0);
        let bg = background.map(|c| fade(c.to_egui(), common.opacity.get()));
        let shadow = style.shadow_color().map(|c| fade(c.to_egui(), common.opacity.get()));
        let mut x = match style.align {
            Align::Left => row.left(),
            Align::Center => row.center().x - total.min(max_w) / 2.0,
            Align::Right => row.right() - total.min(max_w),
        };
        for (g, (_, icon)) in galleys.into_iter().zip(parts) {
            let w = g.size().x + icon_room(icon) + pad.x * 2.0;
            if x + w > row.left() + max_w + 0.5 {
                break;
            }
            let chip = Rect::from_min_size(pos2(x, row.top()), vec2(w, h));
            match bg {
                Some(bg) => {
                    f.painter.rect_filled(chip, cr(rad), bg);
                }
                None if x > row.left() + 0.5 => {
                    // Plain text parts get a dot between them.
                    f.painter.circle_filled(
                        pos2(x - gap / 2.0, chip.center().y),
                        (px * 0.09).max(1.0),
                        fade(color, 0.6),
                    );
                }
                None => {}
            }
            let mut tx = chip.left() + pad.x;
            if let Some(icon) = icon {
                let c = pos2(tx + icon_w / 2.0, chip.center().y);
                // Cut-outs show the chip (or, without one, a dark tone that reads over art).
                let cut = match bg {
                    Some(bg) if bg.a() > 200 => bg,
                    _ => fade(Color32::from_rgb(24, 26, 31), common.opacity.get()),
                };
                match *icon {
                    ChipIcon::Gamepad => gamepad_glyph(&f.painter, c, icon_w, color, cut),
                    ChipIcon::Deck(r) => deck_glyph(
                        &f.painter,
                        c,
                        px * 0.48,
                        r,
                        fade(Color32::from_rgb(20, 22, 26), common.opacity.get()),
                    ),
                    ChipIcon::ProtonDb([r, g, b]) => {
                        f.painter.circle_filled(c, px * 0.3, fade(Color32::from_rgb(r, g, b), common.opacity.get()));
                    }
                    ChipIcon::Progress(_) => {}
                }
                if !matches!(icon, ChipIcon::Progress(_)) {
                    tx += icon_w + icon_gap;
                }
            }
            let mut p = pos2(tx, chip.center().y - g.size().y / 2.0);
            if let Some(ChipIcon::Progress(v)) = *icon {
                // The text, then the bar under it in the theme's accent.
                p.y = chip.center().y - (g.size().y + extra) / 2.0;
                let track =
                    Rect::from_min_size(pos2(tx, p.y + g.size().y + bar_gap), vec2(g.size().x.max(px * 3.0), bar_h));
                f.painter.rect_filled(track, bar_h / 2.0, fade(color, 0.22));
                let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
                if v > 0.0 {
                    let fill = Rect::from_min_size(track.min, vec2((track.width() * v).max(bar_h), bar_h));
                    let accent = fade(f.theme.file.palette.accent.to_egui(), common.opacity.get());
                    f.painter.rect_filled(fill, bar_h / 2.0, accent);
                }
            }
            paint_galley(&f.painter, p, &g, color, shadow, 0.0);
            x += w + gap;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_rating(
        &mut self,
        f: &mut Frame,
        r: Rect,
        v: f32,
        filled: Option<&str>,
        unfilled: Option<&str>,
        color: Color,
        opacity: f32,
    ) {
        let s = (r.width() / 5.0).min(r.height());
        if s <= 0.0 {
            return;
        }
        let b = f.base;
        // Each star is drawn twice: unfilled, then as far as it is filled.
        b.charge(10 * reading::PILL);
        let size = size_class(s * f.ppp);
        let tf = filled
            .and_then(|p| self.pick_image(f.theme, f.images, &b, p, &[], size))
            .and_then(|p| f.images.get(&p, size));
        let tu = unfilled
            .and_then(|p| self.pick_image(f.theme, f.images, &b, p, &[], size))
            .and_then(|p| f.images.get(&p, size));
        let fill_w = r.left() + s * 5.0 * v;
        let col = fade(color.to_egui(), opacity);
        // Rating images are multiplied by `color` (white star SVGs tinted dark). Without an
        // explicit colour the images keep their own colours.
        let img_tint = if color == Color::RATING_DEFAULT { fade(Color32::WHITE, opacity) } else { col };
        for i in 0..5 {
            let cell = Rect::from_min_size(pos2(r.left() + s * i as f32, r.top()), vec2(s, s));
            match &tu {
                Some(t) => {
                    paint_image(&f.painter, cell, t, Fit::Contain, img_tint, 0.0, 0.0);
                }
                None => star(&f.painter, cell.center(), s * 0.48, fade(col, 0.28)),
            }
            if cell.left() < fill_w {
                let clip = Rect::from_min_max(cell.min, pos2(fill_w.min(cell.right()), cell.bottom()));
                let p = f.painter.with_clip_rect(clip);
                match &tf {
                    Some(t) => {
                        paint_image(&p, cell, t, Fit::Contain, img_tint, 0.0, 0.0);
                    }
                    None => star(&p, cell.center(), s * 0.48, col),
                }
            }
        }
    }
}

/// Whether badge `slot` applies to `g`. Badges Lodestar has no data for never show.
pub(super) fn badge_active(slot: &str, g: &Game) -> bool {
    match slot {
        "favorite" => g.favorite,
        "completed" => matches!(
            g.completion(),
            Some(crate::model::CompletionStatus::Completed | crate::model::CompletionStatus::Beaten)
        ),
        "controller" => g.controller() == Some(ControllerSupport::Full),
        _ => false,
    }
}

impl Renderer {
    /// `Element::Badges`: the badges that apply to the shown game, packed from the start; a
    /// theme picture where the theme has one, else a drawn mark on a dark disc.
    pub(super) fn draw_badges(&mut self, f: &mut Frame, el: &Element) {
        let Element::Badges { common, slots, column, lines, per_line, badge_gap, align, icons, color } = el else {
            return;
        };
        let Some(g) = f.base.game else {
            return;
        };
        let active: Vec<&str> = slots.iter().map(String::as_str).filter(|s| badge_active(s, g)).collect();
        if active.is_empty() {
            return;
        }
        let r = Self::elem_rect(f, common, Vec2::ZERO);
        let (sw, sh) = (f.sw(), f.sh());
        let (mx, my) = (badge_gap[0].get() * sw, badge_gap[1].get() * sh);
        let per = (*per_line).max(1) as usize;
        let lines = (*lines).max(1) as usize;
        let (cols, rows) = if *column { (lines, per) } else { (per, lines) };
        let side = ((r.width() - mx * (cols as f32 - 1.0)) / cols as f32)
            .min((r.height() - my * (rows as f32 - 1.0)) / rows as f32);
        if side < 4.0 {
            return;
        }
        let a = common.opacity.get();
        let tint = color.as_ref().map_or(Color32::WHITE, |c| c.get().to_egui());
        let size = size_class(side * f.ppp);
        f.base.charge(active.len().min(cols * rows) * reading::PILL);
        for (i, slot) in active.iter().enumerate().take(cols * rows) {
            let (cx, cy) = if *column { (i / per, i % per) } else { (i % per, i / per) };
            let x = match align {
                Align::Right => r.right() - side - cx as f32 * (side + mx),
                _ => r.left() + cx as f32 * (side + mx),
            };
            let cell = Rect::from_min_size(pos2(x, r.top() + cy as f32 * (side + my)), vec2(side, side));
            let picture = icons.get(*slot).and_then(|p| f.theme.resolve(p)).filter(|p| !f.images.is_failed(p, size));
            if let Some(p) = picture {
                if let Some(tex) = f.images.get(&p, size) {
                    paint_image(&f.painter, cell, &tex, Fit::Contain, fade(tint, a), 0.0, 0.0);
                }
                continue;
            }
            let c = cell.center();
            let rad = side * 0.46;
            let disc = Color32::from_rgba_unmultiplied(12, 14, 18, 200);
            f.painter.circle_filled(c, rad, fade(disc, a));
            let mark = fade(Color32::WHITE, a);
            match *slot {
                "favorite" => {
                    let accent = f.theme.file.palette.accent.to_egui();
                    star(&f.painter, c, rad * 0.62, fade(favorite_star_color(accent), a));
                }
                "completed" => {
                    let w = (side * 0.09).max(1.5);
                    let pts = [
                        c + vec2(-rad * 0.45, 0.0),
                        c + vec2(-rad * 0.12, rad * 0.34),
                        c + vec2(rad * 0.48, -rad * 0.32),
                    ];
                    f.painter.line_segment([pts[0], pts[1]], Stroke::new(w, mark));
                    f.painter.line_segment([pts[1], pts[2]], Stroke::new(w, mark));
                }
                _ => gamepad_glyph(&f.painter, c, rad * 1.3, mark, fade(disc, a)),
            }
        }
    }
}

impl Renderer {
    /// The controller hints of the screen in a theme's help bar: the bar's `buttons` only (in
    /// the screen's order), fitted to its box and the screen (`fit_hints`).
    pub(super) fn draw_help_bar(&mut self, f: &mut Frame, el: &Element) {
        let Element::HelpBar {
            common,
            style,
            icon_color,
            background,
            buttons,
            entry_spacing,
            label_spacing,
            button_scale,
            glyphs,
        } = el
        else {
            return;
        };
        let shown: Vec<Hint>;
        let hints: &[Hint] = if *glyphs {
            // A theme's own prompt: the button whatever the screen's hints are, no label.
            shown = buttons.iter().filter_map(|b| button_named(b)).map(|b| Hint::new(b, "")).collect();
            &shown
        } else if buttons.is_empty() && !style.upper() {
            f.scene.hints
        } else {
            let wanted: Vec<Button> = buttons.iter().filter_map(|b| button_named(b)).collect();
            // The first filtered bar drawn also carries the hints that must show which no bar
            // of the view lists (the way back from the in-game Library when only A and Start
            // are listed).
            let first = !std::mem::replace(&mut f.bar_drawn, true);
            let orphan = |h: &Hint| {
                first && h.always && f.bar_buttons.as_ref().is_some_and(|listed| !listed.contains(&h.button))
            };
            shown = f
                .scene
                .hints
                .iter()
                .filter(|h| buttons.is_empty() || wanted.contains(&h.button) || orphan(h))
                .map(|h| Hint {
                    label: if style.upper() { h.label.to_uppercase() } else { h.label.clone() },
                    ..h.clone()
                })
                .collect();
            &shown
        };
        if hints.is_empty() {
            return;
        }
        let (sw, sh) = (f.sw(), f.sh());
        let px0 = style.font_size.get() * sh * f.ts;
        let metrics = |px: f32| HintMetrics {
            glyph_h: px * button_scale.unwrap_or(1.35),
            gap: if *glyphs { 0.0 } else { label_spacing.as_ref().map_or(px * 0.45, |s| s.get() * sw) },
            spacing: entry_spacing.as_ref().map_or(px * 1.5, |s| s.get() * sw),
        };
        let fam = f.fonts.family(f.theme, style.font.as_deref());
        // A theme's own prompt is a slot sized for a pad's button: keys go in as round keycaps.
        let prompts = if *glyphs { f.scene.prompts.in_pad_slots() } else { f.scene.prompts };
        let width =
            |k: usize, px: f32| hints_width_with(&f.painter, &hints[..k], prompts, fam.clone(), px, metrics(px));
        // Room around the hints: the theme's padding, else 0.8 × the label size at each end.
        let pad = |px: f32| {
            common.padding.as_ref().map_or(vec2(px * 0.8, 0.0), |p| vec2(p.left.get() * sh, p.top.get() * sh))
        };
        let height = |px: f32| match &common.padding {
            Some(_) => metrics(px).glyph_h.max(px * 1.2) + pad(px).y * 2.0,
            None => px * 2.0,
        };
        // Auto size (0) = the hints' own width, so `origin` places the bar correctly (a
        // screen-wide natural box pushed right-anchored bars off the left edge).
        let all = width(hints.len(), px0);
        let r = Self::text_rect(f, common, vec2(all + pad(px0).x * 2.0, height(px0)));
        // Too many / too long hints for the box (or the screen): smaller, then fewer, never
        // overflowing.
        let room = (r.intersect(f.screen).width() - pad(px0).x * 2.0).max(1.0);
        let keep = drop_extras(hints, px0, room, width);
        let (count, px) = fit_hints(keep, px0, room, width);
        let fitted = (count, px) != (hints.len(), px0);
        let hints = &hints[..count];
        let r = if common.size[0] <= 0.0 && fitted {
            // An auto-sized bar hugs what it shows, still anchored by its origin.
            Self::text_rect(f, common, vec2(width(count, px) + pad(px).x * 2.0, height(px0)))
        } else {
            r
        };
        if let Some(bg) = background {
            let rad = common.radius().map_or(0.0, |r| r * sh).min(r.height() / 2.0);
            f.painter.rect_filled(r, cr(rad), fade(bg.average().to_egui(), common.opacity.get()));
        }
        let text = fade(style.color.get().to_egui(), common.opacity.get());
        let icon = icon_color.as_ref().map_or_else(|| fade(style.color.get().to_egui(), 0.92), |c| c.get().to_egui());
        let icon_text = if luminance(icon) > 0.5 { Color32::from_rgb(20, 22, 28) } else { Color32::WHITE };
        let inner = r.intersect(f.screen).shrink2(vec2(pad(px).x, 0.0));
        paint_hints_shadow(
            &f.painter,
            inner,
            hints,
            prompts,
            fam,
            (px, metrics(px)),
            (text, style.shadow_color().map(|c| fade(c.to_egui(), common.opacity.get()))),
            fade(icon, common.opacity.get()),
            icon_text,
            style.align,
        );
    }
}
