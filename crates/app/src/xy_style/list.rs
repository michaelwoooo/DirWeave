//! Parsed once per pane and applied style, not once per visible cell.
use super::Style;
use crate::theme;
use gpui::{Div, Hsla, Pixels, Rgba, SharedString, div, prelude::*, px, rgb};
use std::sync::{
    Arc,
    atomic::{AtomicI32, Ordering},
};

static SPACING: AtomicI32 = AtomicI32::new(2);

pub(super) fn set_spacing(style: &Style) {
    SPACING.store(style.number("spacing", 2).clamp(0, 64), Ordering::Relaxed);
}

pub(crate) fn gap() -> Pixels {
    theme::scaled_px((10 + SPACING.load(Ordering::Relaxed)) as f32)
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Place {
    #[default]
    Browse,
    Search,
    Recycle,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct NameStyle {
    pub(crate) middle: bool,
    pub(crate) round: bool,
    pub(crate) shape: bool,
    pub(crate) full: bool,
}

impl NameStyle {
    pub(crate) fn background(self, d: Div, color: Hsla) -> Div {
        d.bg(color)
            .when(self.round, |d| d.rounded(theme::r_4()))
            .when(self.shape, |d| d.rounded(theme::s_12()))
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Fit {
    pub(crate) enabled: bool,
    min: i32,
    max: i32,
}

impl Fit {
    pub(crate) fn limit(self, width: Pixels) -> Pixels {
        let width = width.max(theme::scaled_px(self.min as f32));
        if self.max == 0 {
            width
        } else {
            width.min(theme::scaled_px(self.max.max(self.min) as f32))
        }
    }
}

#[derive(Default)]
pub(crate) struct ListStyle {
    source: Option<Arc<Style>>,
    place: Place,
    pub(crate) fg: Option<Rgba>,
    pub(crate) bg: Option<Rgba>,
    pub(crate) inactive: Option<Rgba>,
    pub(crate) sort: Option<Rgba>,
    pub(crate) focus: Option<Rgba>,
    pub(crate) selected: Option<Rgba>,
    pub(crate) number_fg: Option<Rgba>,
    pub(crate) number_bg: Option<Rgba>,
    pub(crate) mark: Option<Rgba>,
    pub(crate) vertical: bool,
    grid: Option<Rgba>,
    grid_style: i32,
    translucent: bool,
    selection: i32,
    border: i32,
    focus_style: i32,
    underline: bool,
    focused: Option<(Rgba, Rgba)>,
    unfocused: Option<(Rgba, Rgba)>,
    pub(crate) name: NameStyle,
    pub(crate) light_ext: bool,
    pub(crate) name_only: bool,
    pub(crate) dim_icons: bool,
    pub(crate) clipboard_bg: bool,
    pub(crate) row_delta: i32,
    pub(crate) fit_name: Fit,
    pub(crate) fit_size: bool,
    pub(crate) ignore_headers: bool,
    pub(crate) fit_columns: Fit,
    pub(crate) margin: i32,
    pub(crate) cell_size: SharedString,
    pub(crate) cell_date: SharedString,
    pub(crate) cell_type: SharedString,
    pub(crate) global: bool,
    pub(crate) forget_tab: bool,
}

impl ListStyle {
    pub(crate) fn same_source(&self, source: &std::sync::Weak<Style>) -> bool {
        self.source
            .as_ref()
            .is_some_and(|s| std::ptr::eq(Arc::as_ptr(s), source.as_ptr()))
    }

    pub(crate) fn sync(&mut self, place: Place) -> bool {
        if !theme::classic() {
            if self.source.is_none() {
                return false;
            }
            *self = Self::default();
        } else {
            let style = super::current();
            if self.place == place
                && self
                    .source
                    .as_ref()
                    .is_some_and(|old| Arc::ptr_eq(old, &style))
            {
                return false;
            }
            *self = Self::read(style, place);
        }
        true
    }

    fn read(style: Arc<Style>, place: Place) -> Self {
        let prefix = match place {
            Place::Browse => "list_",
            Place::Search => "search_",
            Place::Recycle => "recycle_",
        };
        let color = |key: &str| style.color(key).map(rgb);
        let local = |key: &str| color(&format!("{prefix}{key}"));
        let on = |key| style.flag(key, false);
        let mode = |key| style.number(key, 0).clamp(0, 2);
        let cell = |key| {
            if on("custom_cells") {
                SharedString::from(style.text(key, "").to_owned())
            } else {
                SharedString::default()
            }
        };
        let limit = |key, default| style.number(key, default).clamp(0, 65535);
        Self {
            place,
            fg: local("fg"),
            bg: local("bg"),
            sort: local("sort"),
            focus: local("focus"),
            selected: local("selected"),
            grid: local("grid"),
            inactive: color("inactive_bg"),
            number_fg: color("number_fg"),
            number_bg: color("number_bg"),
            mark: color(if place == Place::Search {
                "mark2"
            } else {
                "mark1"
            }),
            grid_style: style.number("grid_style", 0).clamp(0, 3),
            vertical: style.flag("vertical_grid", true),
            translucent: on("translucent_grid"),
            selection: mode("selection_style"),
            border: mode("border_style"),
            focus_style: match mode("focus_style") {
                2 => 2,
                _ if on("dotted_focus") => 1,
                n => n,
            },
            underline: on("underline_selected"),
            focused: on("focused_custom").then(|| {
                (
                    rgb(style.rgb("focused_fg", 0xffffff)),
                    rgb(style.rgb("focused_bg", 0x0078d7)),
                )
            }),
            unfocused: on("unfocused_custom").then(|| {
                (
                    rgb(style.rgb("unfocused_fg", 0)),
                    rgb(style.rgb("unfocused_bg", 0xd0dbe6)),
                )
            }),
            name: NameStyle {
                middle: on("middle_ellipsis"),
                round: on("round_bg"),
                shape: on("shape_bg"),
                full: on("full_column"),
            },
            light_ext: on("light_ext"),
            name_only: on("name_only"),
            dim_icons: on("clipboard_dim"),
            clipboard_bg: on("clipboard_bg"),
            row_delta: style.number("row_spacing", 2).clamp(0, 128) - 2,
            fit_name: Fit {
                enabled: on("autofit_name"),
                min: limit("name_min", 219),
                max: limit("name_max", 0),
            },
            fit_size: on("autofit_size"),
            ignore_headers: on("ignore_headers"),
            fit_columns: Fit {
                enabled: on("autofit_columns"),
                min: limit("column_min", 0),
                max: limit("column_max", 0),
            },
            margin: limit("name_margin", 0),
            cell_size: cell("cell_size"),
            cell_date: cell("cell_date"),
            cell_type: cell("cell_type"),
            global: on("global_style"),
            forget_tab: !style.flag("remember_tabs", true),
            source: Some(style),
        }
    }

    fn custom(&self, focused: bool) -> Option<(Rgba, Rgba)> {
        if focused {
            self.focused
        } else {
            self.unfocused
        }
    }

    pub(crate) fn ink(&self, selected: bool, focused: bool) -> Option<Hsla> {
        let custom = if selected {
            self.custom(focused).map(|c| c.0)
        } else {
            None
        };
        custom.or(self.fg).map(Into::into)
    }

    pub(crate) fn ring_on_single(&self) -> bool {
        self.focus_style == 1 || self.focus.is_some() || self.border == 1
    }

    pub(crate) fn wash(&self, d: Div, selected: bool, cursor: bool, focused: bool) -> Div {
        if self.source.is_none() {
            return d;
        }
        let ring = cursor && focused && self.focus_style != 2;
        let fill = if selected {
            self.custom(focused)
                .map(|c| c.1)
                .or(self.selected)
                .or_else(|| match self.selection {
                    1 => Some(theme::wash_strong()),
                    2 => Some(theme::wash()),
                    _ => None,
                })
        } else if cursor && focused {
            self.focus
        } else {
            None
        };
        d.when_some(fill, |d, c| d.bg(c))
            .when(self.border != 0, |d| d.rounded(px(0.)))
            .when(selected && self.border == 1, |d| {
                d.border_color(theme::signal_line())
            })
            .when(selected && self.selection == 2, |d| {
                d.border_l_2().border_color(theme::signal_line())
            })
            .when(cursor && !ring, |d| d.border_color(theme::clear()))
            .when(ring && self.focus_style == 1, |d| d.border_dashed())
            .when(ring, |d| {
                d.border_color(self.focus.unwrap_or_else(theme::signal_line))
            })
            .when(selected && self.underline, |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(px(1.))
                        .bg(theme::signal_line()),
                )
            })
    }

    fn guide(&self, mut c: Rgba) -> Rgba {
        if self.translucent {
            c.a *= 0.5;
        }
        c
    }

    pub(crate) fn rule(&self) -> Rgba {
        self.guide(self.grid.unwrap_or_else(theme::column_rule))
    }

    pub(crate) fn stripe(&self, ix: usize) -> Option<Rgba> {
        let step = match self.grid_style {
            1 => 1,
            2 => 2,
            _ => return None,
        };
        (ix / step % 2 == 1).then(|| {
            self.guide(self.grid.unwrap_or_else(|| {
                let mut c = theme::list_ink();
                c.a = 0.025;
                c
            }))
        })
    }

    pub(crate) fn horizontal(&self) -> Option<Div> {
        (self.grid_style == 3).then(|| {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .h(px(1.))
                .bg(self.rule())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(values: &[(&str, &str)]) -> Arc<Style> {
        Arc::new(Style {
            values: values
                .iter()
                .map(|&(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
            ..Style::default()
        })
    }

    #[test]
    fn list_palettes_and_selection_overrides_are_independent() {
        let raw = settings(&[
            ("list_fg", "445566"),
            ("search_fg", "223344"),
            ("recycle_fg", "001122"),
            ("mark1", "010203"),
            ("mark2", "040506"),
            ("focused_custom", "1"),
            ("focused_fg", "#aabbcc"),
            ("unfocused_fg", "334455"),
        ]);
        for (place, fg) in [
            (Place::Browse, 0x445566),
            (Place::Search, 0x223344),
            (Place::Recycle, 0x001122),
        ] {
            let style = ListStyle::read(raw.clone(), place);
            assert_eq!(style.ink(false, true), Some(rgb(fg).into()));
            assert_eq!(style.ink(true, false), Some(rgb(fg).into()));
            assert_eq!(style.ink(true, true), Some(rgb(0xaabbcc).into()));
            assert_eq!(
                style.mark,
                Some(rgb(if place == Place::Search {
                    0x040506
                } else {
                    0x010203
                }))
            );
        }
    }

    #[test]
    fn classic_rows_are_plain_unless_stripes_are_selected() {
        for place in [Place::Browse, Place::Search, Place::Recycle] {
            let plain = ListStyle::read(settings(&[]), place);
            assert!((0..6).all(|ix| plain.stripe(ix).is_none()));
            assert!(plain.horizontal().is_none());
            assert!(plain.vertical);

            let striped = ListStyle::read(settings(&[("grid_style", "1")]), place);
            assert!(striped.stripe(0).is_none());
            assert!(striped.stripe(1).is_some());
        }
    }

    #[test]
    fn grid_styles_and_cell_defaults_follow_their_switches() {
        let style = ListStyle::read(
            settings(&[
                ("list_grid", "123456"),
                ("grid_style", "2"),
                ("translucent_grid", "true"),
                ("cell_date", "--"),
            ]),
            Place::Browse,
        );
        assert_eq!(
            (0..6)
                .map(|ix| style.stripe(ix).is_some())
                .collect::<Vec<_>>(),
            [false, false, true, true, false, false]
        );
        assert_eq!(style.rule().a, 0.5);
        assert!(style.cell_date.is_empty());
        let style = ListStyle::read(
            settings(&[
                ("custom_cells", "1"),
                ("cell_date", "--"),
                ("vertical_grid", "0"),
                ("grid_style", "3"),
            ]),
            Place::Browse,
        );
        assert_eq!(style.cell_date.as_ref(), "--");
        assert!(!style.vertical && style.stripe(1).is_none());
    }

    #[test]
    fn zero_width_limit_is_unbounded_and_reversed_limits_are_safe() {
        let style = ListStyle::read(
            settings(&[
                ("name_min", "0"),
                ("name_max", "0"),
                ("column_min", "120"),
                ("column_max", "30"),
                ("autofit_size", "1"),
            ]),
            Place::Browse,
        );
        assert_eq!(style.fit_name.limit(px(5000.)), px(5000.));
        assert_eq!(style.fit_columns.limit(px(60.)), theme::scaled_px(120.));
        assert!(style.fit_size && !style.fit_columns.enabled);
    }
}
