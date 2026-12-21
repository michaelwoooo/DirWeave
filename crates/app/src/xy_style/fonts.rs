//! Classic typography. Keep points in settings so switching monitors doesn't rewrite sizes.
use super::Style;
use crate::{settings::SettingsStore, theme};
use std::sync::Arc;

const MIN_PT: f32 = 6.;
const MAX_PT: f32 = 72.;

fn points(raw: &str) -> Option<f32> {
    raw.trim()
        .parse::<f32>()
        .ok()
        .filter(|pt| (MIN_PT..=MAX_PT).contains(pt))
}

pub(crate) fn apply(style: &Style) {
    let choice = |family, size| {
        let name = style.text(family, "").trim();
        theme::FontChoice {
            family: (!name.is_empty() && name.len() <= 256 && !name.contains(char::is_control))
                .then(|| name.to_owned().into()),
            points: points(style.text(size, "")),
        }
    };
    theme::set_classic_fonts(
        choice("font_main", "size_main"),
        choice("font_controls", "size_controls"),
        choice("font_regex", "size_regex"),
        choice("font_code", "size_code"),
    );
}

fn zoomed(raw: &str, steps: i32) -> String {
    let pt = (points(raw).unwrap_or(9.08) + steps as f32).clamp(MIN_PT, MAX_PT);
    format!("{pt:.2}")
}

pub(crate) fn zoom(steps: i32, cx: &mut gpui::App) {
    SettingsStore::global(cx).update(cx, |store, cx| {
        let size = store.settings.xy_style.text("size_main", "");
        let new = zoomed(size, steps);
        if new != size {
            store.update(
                |s| {
                    Arc::make_mut(&mut s.xy_style)
                        .values
                        .insert("size_main".into(), new);
                },
                cx,
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_fractional_points_and_rejects_invalid_sizes() {
        assert_eq!(zoomed("", 1), "10.08");
        assert_eq!(zoomed("10.08", -1), "9.08");
        assert_eq!(zoomed("8", -10), "6.00");
        assert_eq!(zoomed("71", 4), "72.00");
        for invalid in ["", "NaN", "inf", "5", "73", "-12"] {
            assert_eq!(points(invalid), None);
        }
    }
}
