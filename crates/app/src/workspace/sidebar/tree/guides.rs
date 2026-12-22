//! Classic tree connectors. Each row paints its own slice, including the gap above it.
//! Siblings share the columns that run past their parent to later branches.

use gpui::{
    Bounds, IntoElement, Pixels, Rgba, Styled, canvas, checkerboard, fill, point, px, rgb, size,
};
use std::rc::Rc;

use crate::{theme, xy_style::Style};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Dots,
    Trace,
}

struct Column {
    level: usize,
    line: Line,
    outer: Option<Rc<Self>>,
}

#[derive(Clone, Copy)]
pub(super) struct Trace {
    pub(super) color: Rgba,
    pub(super) width: Pixels,
}

impl Trace {
    pub(super) fn new(style: &Style, right: bool) -> Option<Self> {
        let width = style.number("trace_width", 1).clamp(0, 16);
        (width > 0).then(|| Self {
            color: if style.flag("trace_match_bar", true) {
                crate::prefs::classic_pane_color(true, right).into()
            } else {
                rgb(style.rgb("trace", 0xb6e956))
            },
            width: theme::scaled_px(width as f32),
        })
    }
}

#[derive(Clone, Default)]
pub(in crate::workspace::sidebar) struct Branch {
    outer: Option<Rc<Column>>,
    // Parent's column: turn into this row, or continue down to a later sibling.
    turn: bool,
    below: Option<Line>,
    pub(super) trace: Option<Trace>,
}

impl Branch {
    pub(super) fn root(trace: Option<Trace>) -> Self {
        Self {
            trace,
            ..Self::default()
        }
    }

    /// Only the ancestors of the current folder have a `target` child. Before that child the
    /// parent's trace crosses even expanded siblings; after the turn only dots continue.
    pub(super) fn children(
        &self,
        depth: usize,
        count: usize,
        target: Option<usize>,
    ) -> impl Fn(usize) -> Self + use<> {
        let mut outer = self.outer.clone();
        if let Some(line) = self.below {
            outer = Some(Rc::new(Column {
                level: depth - 1,
                line,
                outer,
            }));
        }
        let trace = self.trace;
        move |ix| Self {
            outer: outer.clone(),
            turn: target == Some(ix),
            below: (ix + 1 < count).then_some(if target.is_some_and(|at| ix < at) {
                Line::Trace
            } else {
                Line::Dots
            }),
            trace,
        }
    }

    /// `down` is the segment from the expander to the first child, if any. A checkerboard
    /// one device pixel wide gives a dotted rule in one quad, independent of its length.
    pub(super) fn draw(
        &self,
        depth: usize,
        down: Option<bool>,
        current: bool,
    ) -> impl IntoElement + use<> {
        let branch = self.clone();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let pixel = px(1. / window.scale_factor());
                let dots =
                    checkerboard(rgb(if theme::is_dark() { 0x656565 } else { 0xbdbdbd }), 1.);
                let first = bounds.left() + theme::s_4() + theme::s_20() / 2.;
                let indent = super::tree_indent();
                let x = |level| first + indent * level as f32;
                let y = bounds.center().y;
                let top = bounds.top() - theme::s_2(); // sidebar/layout.rs: places_list.gap
                let bottom = bounds.bottom();
                let pen = |line| match branch.trace {
                    Some(trace) if line == Line::Trace => {
                        (trace.width.max(pixel), gpui::solid_background(trace.color))
                    }
                    _ => (pixel, dots),
                };
                let mut vertical = |level, from, to, line| {
                    let (w, color) = pen(line);
                    window.paint_quad(fill(
                        Bounds::new(point(x(level) - w / 2., from), size(w, to - from)),
                        color,
                    ));
                };
                let mut outer = branch.outer.as_deref();
                while let Some(column) = outer {
                    vertical(column.level, top, bottom, column.line);
                    outer = column.outer.as_deref();
                }
                if let Some(active) = down {
                    vertical(
                        depth,
                        y,
                        bottom,
                        if active { Line::Trace } else { Line::Dots },
                    );
                }
                let elbow = if branch.turn || current {
                    Line::Trace
                } else {
                    Line::Dots
                };
                let (w, color) = pen(elbow);
                let mut left = x(depth);
                if depth > 0 {
                    let above = if branch.turn {
                        Line::Trace
                    } else {
                        branch.below.unwrap_or(Line::Dots)
                    };
                    if branch.below == Some(above) {
                        // A through-line is one quad: no change of dot phase at the junction.
                        vertical(depth - 1, top, bottom, above);
                    } else {
                        vertical(depth - 1, top, y, above);
                        if let Some(line) = branch.below {
                            vertical(depth - 1, y, bottom, line);
                        }
                    }
                    left = x(depth - 1) - w / 2.;
                }
                let icon = x(depth) + theme::s_20() / 2. + theme::s_4();
                window.paint_quad(fill(
                    Bounds::new(point(left, y - w / 2.), size(icon - left, w)),
                    color,
                ));
            },
        )
        .absolute()
        .inset_0()
    }
}

/// Keep the existing 20 px hit target, with a small square centered on the guide junction.
pub(super) fn expander(expanded: bool, mark: Option<Rgba>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let dark = theme::is_dark();
            let ink = rgb(if dark { 0xc6d6e6 } else { 0x405f79 });
            let edge = mark.unwrap_or_else(|| rgb(if dark { 0x8397a9 } else { 0x8ca3b6 }));
            let center = bounds.center();
            let side = theme::scaled_px(9.);
            window.paint_quad(gpui::quad(
                Bounds::centered_at(center, size(side, side)),
                px(0.),
                rgb(if dark { 0x242b32 } else { 0xffffff }),
                px(1.),
                edge,
                gpui::BorderStyle::Solid,
            ));
            let len = theme::scaled_px(5.);
            let w = px(1.);
            window.paint_quad(fill(Bounds::centered_at(center, size(len, w)), ink));
            if !expanded {
                window.paint_quad(fill(Bounds::centered_at(center, size(w, len)), ink));
            }
        },
    )
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_crosses_expanded_siblings_then_turns_only_at_its_target() {
        let siblings = Branch::default().children(0, 3, Some(1));
        let first = siblings(0);
        assert!(!first.turn);
        assert_eq!(first.below, Some(Line::Trace));
        let nested = first.children(1, 2, None)(0).children(2, 1, None)(0);
        let inner = nested.outer.as_deref().unwrap();
        assert_eq!((inner.level, inner.line), (1, Line::Dots));
        let outer = inner.outer.as_deref().unwrap();
        assert_eq!((outer.level, outer.line), (0, Line::Trace));

        let target = siblings(1);
        assert!(target.turn);
        assert_eq!(target.below, Some(Line::Dots));
        let selected = target.children(1, 1, Some(0))(0);
        assert!(selected.turn);
        assert_eq!(selected.below, None);
        assert_eq!(selected.outer.as_deref().unwrap().line, Line::Dots);

        let last = siblings(2);
        assert!(!last.turn);
        assert_eq!(last.below, None);
        assert!(last.children(1, 1, None)(0).outer.is_none());
    }

    #[test]
    fn trace_color_and_width_overrides_do_not_disable_ordinary_guides() {
        let mut style = Style::default();
        style.values.insert("trace_match_bar".into(), "0".into());
        style.values.insert("trace".into(), "#123456".into());
        style.values.insert("trace_width".into(), "4".into());
        let custom = Trace::new(&style, true).unwrap();
        assert_eq!(custom.color, rgb(0x123456));
        assert_eq!(custom.width, theme::scaled_px(4.));
        style.values.insert("trace_width".into(), "0".into());
        let root = Branch::root(Trace::new(&style, false));
        assert!(root.trace.is_none());
        let children = root.children(0, 2, None);
        assert_eq!(children(0).below, Some(Line::Dots));
        assert_eq!(children(1).below, None);
    }
}
