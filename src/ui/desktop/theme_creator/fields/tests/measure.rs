//! Every label and control fits its column, measured with the fonts the creator draws with.

use super::*;

/// Every row label under `rows`, with how far in its table is drawn. A map's entry and a
/// section of the theme open in the panel's place (one level is drilled into, not indented),
/// and `transitions` is the Motion group itself.
fn labels(rows: &[Row], depth: usize, out: &mut Vec<(String, usize)>) {
    for r in rows {
        out.push((r.label.to_string(), depth));
        let (w, inner) = match &r.widget {
            Widget::Map(e) => (*e, depth),
            Widget::List(e) => (*e, depth + 1),
            w if r.path == "transitions" => (w, depth),
            w => (w, depth + 1),
        };
        if let Some(sub) = w.table() {
            labels(sub, inner, out);
        }
    }
}

/// Every choice's words on screen.
fn choices(rows: &[Row], out: &mut Vec<String>) {
    for r in rows {
        let mut w = &r.widget;
        while let Widget::List(e) | Widget::Map(e) | Widget::Shorthand(_, e) = w {
            if let Widget::Shorthand(Widget::Choice(c), _) = w {
                out.extend(c.iter().map(|(_, l)| l.to_string()));
            }
            w = e;
        }
        if let Widget::Choice(c) = w {
            out.extend(c.iter().map(|(_, l)| l.to_string()));
        }
        if let Some(sub) = w.table() {
            choices(sub, out);
        }
    }
}

/// How wide each text is at `size`, in the creator's fonts (egui's own: the theme's fonts are
/// only added as fallbacks).
fn widths(texts: &[String], size: f32) -> Vec<f32> {
    let ctx = egui::Context::default();
    let mut out = Vec::new();
    ctx.run_ui(egui::RawInput::default(), |ui| {
        out = ui.ctx().fonts_mut(|f| {
            texts
                .iter()
                .map(|t| f.layout_no_wrap(t.clone(), egui::FontId::proportional(size), egui::Color32::WHITE).size().x)
                .collect()
        });
    })
    .textures_delta
    .clear();
    out
}

fn every_table() -> Vec<&'static [Row]> {
    let mut all: Vec<&'static [Row]> = kinds::KINDS.iter().map(|k| k.own).collect();
    all.extend([common::COMMON, common::BOX_KEYS]);
    all.extend(rows_for_file().iter().filter_map(|r| r.widget.table()));
    all
}

#[test]
fn every_label_fits_its_column() {
    let mut found = Vec::new();
    for rows in every_table() {
        labels(rows, 0, &mut found);
    }
    found.extend(kinds::KINDS.iter().map(|k| (k.label.to_string(), 0)));
    found.extend(rows_for_file().iter().map(|r| (r.label.to_string(), 0)));
    found.extend(Group::ALL.iter().map(|g| (g.title("").to_string(), 0)));
    let texts: Vec<String> = found.iter().map(|(t, _)| t.clone()).collect();
    let too_wide: Vec<String> = found
        .iter()
        .zip(widths(&texts, LABEL_SIZE))
        .filter(|((_, depth), w)| *w >= LABEL_WIDTH - INDENT * *depth as f32)
        .map(|((t, depth), w)| format!("{t} ({w:.0} pt at depth {depth})"))
        .collect();
    assert!(too_wide.is_empty(), "labels wider than their column: {too_wide:?}");
    assert!(found.len() > 400, "{}", found.len());
}

#[test]
fn every_control_fits_its_row() {
    for rows in every_table() {
        let mut stack = vec![rows];
        while let Some(rows) = stack.pop() {
            for r in rows {
                if let Form::Inline(w) = r.widget.form() {
                    assert!(w <= INLINE_WIDTH, "{}", r.path);
                }
                if let Some(sub) = r.widget.table() {
                    stack.push(sub);
                }
            }
        }
    }
    // A choice fills its control: its words fit beside the drop-down's arrow.
    let mut words = Vec::new();
    for rows in every_table() {
        choices(rows, &mut words);
    }
    let too_wide: Vec<String> = words
        .iter()
        .zip(widths(&words, LABEL_SIZE))
        .filter(|(_, w)| *w > INLINE_WIDTH - 24.0)
        .map(|(t, w)| format!("{t} ({w:.0} pt)"))
        .collect();
    assert!(too_wide.is_empty(), "choices wider than their control: {too_wide:?}");
}
