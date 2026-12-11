//! Centered confirmation card for the launch prompts ("Another game is running — Close & start
//! / Cancel", "Quit Lodestar? — Minimise / Quit / Cancel"): A / X / B, or a click on a button.

use super::look::Look;
use crate::theme::render::draw::{self as rd, Button, button_glyph, fade, glyph_width};
use crate::ui::launching::{Prompt, PromptAnswer};
use egui::{Color32, Rect, pos2, vec2};

/// Draw the card over everything; returns the button clicked.
pub(super) fn draw_prompt(ui: &egui::Ui, screen: Rect, look: &Look, ask: &Prompt) -> Option<PromptAnswer> {
    let p = ui.painter();
    p.rect_filled(screen, 0.0, Color32::from_black_alpha(170));
    let pad = look.h(0.04);
    let btn_h = look.h(0.058);

    // Buttons, right-aligned: [A primary] [X other] [B Cancel]; the A one is the accent pill.
    let gap = look.h(0.016);
    let mut specs = vec![(Button::A, ask.primary, look.accent, look.accent_text, PromptAnswer::Primary)];
    if let Some(alt) = ask.alt {
        specs.push((Button::X, alt, look.surface_alt, look.text, PromptAnswer::Alt));
    }
    specs.push((Button::B, ask.cancel, look.surface_alt, look.text, PromptAnswer::Cancel));
    let label_font = look.bold(0.022);
    let glyph_h = btn_h * 0.52;
    let galleys: Vec<_> =
        specs.iter().map(|(_, t, _, fg, _)| p.layout_no_wrap((*t).into(), label_font.clone(), *fg)).collect();
    // A pad's round button is as wide as it is tall; a key's pill ("Enter") is wider.
    let glyph_ws: Vec<f32> =
        specs.iter().map(|(b, ..)| glyph_width(p, look.prompts, *b, glyph_h, &look.bold)).collect();
    let widths: Vec<f32> = galleys
        .iter()
        .zip(&glyph_ws)
        .map(|(g, gw)| btn_h * 0.32 + gw + btn_h * 0.22 + g.size().x + btn_h * 0.42)
        .collect();
    let row_w = widths.iter().sum::<f32>() + gap * (widths.len() - 1) as f32;

    // Wider only where the buttons would come closer to the card's left edge than its margin
    // (keys' pills with a long answer, or large text), within the screen.
    let w = (look.sw * 0.42).clamp(look.h(0.62), look.sw * 0.9);
    let w = if row_w + 2.0 * pad > w { (row_w + 2.0 * pad).min(screen.width()) } else { w };
    let inner_w = w - 2.0 * pad;
    let title = rd::layout_line(p, &ask.title, look.title(0.036), look.text, inner_w);
    let body = p.layout(ask.body.clone(), look.font(0.023), look.text, inner_w);
    let hint = p.layout(ask.hint.clone(), look.font(0.018), look.dim, inner_w);
    let h = pad
        + title.size().y
        + look.h(0.018)
        + body.size().y
        + look.h(0.012)
        + hint.size().y
        + look.h(0.04)
        + btn_h
        + pad;
    let card = Rect::from_center_size(screen.center(), vec2(w, h));
    rd::drop_shadow(p, card, look.h(0.016), 0.9);
    p.rect_filled(card, rd::cr(look.h(0.016)), look.surface);
    let mut y = card.top() + pad;
    let x = card.left() + pad;
    p.galley(pos2(x, y), title.clone(), look.text);
    y += title.size().y + look.h(0.018);
    p.galley(pos2(x, y), body.clone(), look.text);
    y += body.size().y + look.h(0.012);
    p.galley(pos2(x, y), hint.clone(), look.dim);
    y += hint.size().y + look.h(0.04);

    let mut bx = card.right() - pad - row_w;
    let pointer = ui.input(|i| i.pointer.hover_pos().map(|p| (p, i.pointer.primary_clicked())));
    let mut clicked = None;
    for ((((b, _, fill, fg, answer), g), bw), gw) in specs.iter().zip(galleys).zip(widths).zip(glyph_ws) {
        let r = Rect::from_min_size(pos2(bx, y), vec2(bw, btn_h));
        let hover = pointer.is_some_and(|(pos, _)| r.contains(pos));
        p.rect_filled(r, rd::cr(btn_h / 2.0), if hover { fade(*fill, 0.85) } else { *fill });
        let gc = pos2(r.left() + btn_h * 0.32 + gw / 2.0, r.center().y);
        // Glyph in the label colour with the button's fill cut out, so it reads on both pills.
        button_glyph(p, gc, glyph_h, *b, look.prompts, *fg, *fill, look.bold.clone());
        p.galley(pos2(gc.x + gw / 2.0 + btn_h * 0.22, r.center().y - g.size().y / 2.0), g, *fg);
        if let Some((pos, true)) = pointer
            && r.contains(pos)
        {
            clicked = Some(*answer);
        }
        bx += bw + gap;
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::style::Mark;
    use crate::input::{ButtonStyle, Prompts};
    use crate::ui::launching::PromptKind;

    /// Each answer's label keeps the same gap after its key's pill as after a pad's round
    /// button ("Enter" is much wider than that button).
    #[test]
    fn a_label_keeps_its_gap_after_its_keys_pill() {
        let dir = tempfile::tempdir().unwrap();
        let st = crate::app::AppState::for_test(dir.path());
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0));
        let ask = Prompt {
            kind: PromptKind::Close,
            title: "Quit Lodestar?".into(),
            body: "A game is still running.".into(),
            hint: String::new(),
            primary: "Minimise",
            alt: Some("Quit"),
            cancel: "Cancel",
        };
        let mut look = Look::new(&st, screen);
        look.prompts = Prompts::new(ButtonStyle::Keyboard, false);
        let ctx = egui::Context::default();
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let out = ctx.run_ui(input, |ui| {
            draw_prompt(ui, screen, &look, &ask);
        });
        let texts: Vec<(String, Rect)> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.visual_bounding_rect())),
                _ => None,
            })
            .collect();
        let find = |text: &str, y: Option<f32>| {
            texts
                .iter()
                .find(|(t, r)| t == text && y.is_none_or(|y| (r.center().y - y).abs() < 4.0))
                .unwrap_or_else(|| panic!("{text} drawn"))
                .1
        };
        let btn_h = look.h(0.058);
        let glyph_h = btn_h * 0.52;
        for (button, label) in [(Button::A, "Minimise"), (Button::X, "Quit"), (Button::B, "Cancel")] {
            let label = find(label, None);
            let Mark::Text(key) = look.prompts.face(button).mark else { unreachable!("keys are text") };
            // The letters sit in the middle of a pill 0.6 × its height wider, at least 1.3 × wide.
            let letters = find(key, Some(label.center().y));
            let pill_right = letters.center().x + (letters.width() / 2.0 + glyph_h * 0.3).max(glyph_h * 0.65);
            let gap = label.left() - pill_right;
            assert!(gap >= btn_h * 0.2, "{key}: {gap} between the pill and its label");
        }
    }
    /// The buttons keep the card's margin on both sides, with a pad or keys, at every window and
    /// text size: where the row doesn't fit with the margin, the card grows to hold it.
    #[test]
    fn the_buttons_keep_the_cards_margin() {
        use crate::config::TextSize;
        let ask = Prompt {
            kind: PromptKind::Close,
            title: "Quit Lodestar?".into(),
            body: "A game is still running. Keep Lodestar running in the system tray to record the session, \
                   or quit now: the game keeps running and Lodestar picks it up again when it starts."
                .into(),
            hint: "Choose what closing does in Settings → General.".into(),
            primary: "Hide to the tray",
            alt: Some("Quit"),
            cancel: "Cancel",
        };
        let dir = tempfile::tempdir().unwrap();
        let mut st = crate::app::AppState::for_test(dir.path());
        let mut cases = 0;
        for text_size in [TextSize::Small, TextSize::Normal, TextSize::Large, TextSize::Larger] {
            st.config.controller.text_size = text_size;
            for height in [600.0, 720.0, 800.0] {
                for width in (640..=1920).step_by(16) {
                    let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(width as f32, height));
                    for style in [ButtonStyle::Keyboard, ButtonStyle::Xbox] {
                        let mut look = Look::new(&st, screen);
                        look.prompts = Prompts::new(style, false);
                        let ctx = egui::Context::default();
                        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                        let out = ctx.run_ui(input, |ui| {
                            draw_prompt(ui, screen, &look, &ask);
                        });
                        let rects: Vec<&egui::epaint::RectShape> = out
                            .shapes
                            .iter()
                            .filter_map(|s| match &s.shape {
                                egui::Shape::Rect(r) => Some(r),
                                _ => None,
                            })
                            .collect();
                        let card = rects.iter().find(|r| r.fill == look.surface).expect("the card").rect;
                        let (btn_h, pad) = (look.h(0.058), look.h(0.04));
                        let buttons: Vec<Rect> =
                            rects.iter().filter(|r| (r.rect.height() - btn_h).abs() < 0.5).map(|r| r.rect).collect();
                        assert_eq!(buttons.len(), 3);
                        // A card as wide as the screen can't keep its margin; its buttons stay on it.
                        let margin = if card.width() < screen.width() - 0.5 { pad - 0.5 } else { 0.0 };
                        for b in buttons {
                            assert!(
                                b.left() >= card.left() + margin && b.right() <= card.right() - margin,
                                "{width}x{height} {text_size:?} {style:?}: {b:?} within {margin} of {card:?}'s edge"
                            );
                        }
                        cases += 1;
                    }
                }
            }
        }
        assert_eq!(cases, 4 * 3 * 81 * 2);
    }
}
