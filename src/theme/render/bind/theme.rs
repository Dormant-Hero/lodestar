//! `theme.*`: the theme's own folder.

use super::*;

impl Binder<'_> {
    pub(super) fn theme_value(&self, key: &str, out: &mut String) {
        if key == "theme.dir"
            && let Some(d) = self.theme_dir
        {
            out.push_str(&d.to_string_lossy());
        }
    }
}
