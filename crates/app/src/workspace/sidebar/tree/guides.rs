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
        let width = style.number("trace_width", 3).clamp(0, 16);
        (width > 0).then(|| Self {
            color: if style.flag("trace_match_bar", true) {
                crate::prefs::classic_pane_color(true, right).into()
            } else {
                rgb(style.rgb("trace", 0xb6e956))
            },
            width: px(width as f32),
        })
    }
}

#[derive(Clone, Default)]
pub(in crate::workspace::sidebar) struct Branch {
    pub(super) level: usize,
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
        count: usize,
        target: Option<usize>,
    ) -> impl Fn(usize) -> Self + use<> {
        let mut outer = self.outer.clone();
        if let Some(line) = self.below {
            outer = Some(Rc::new(Column {
                level: self.level - 1,
                line,
                outer,
            }));
        }
        let trace = self.trace;
        let level = self.level + 1;
        move |ix| Self {
            level,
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
    pub(super) fn draw(&self, down: Option<bool>, current: bool) -> impl IntoElement + use<> {
        let branch = self.clone();
        let depth = self.level;
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let scale = window.scale_factor();
                let pixel = px(1. / scale);
                // The trace setting is in device pixels, like the dotted rule at its center.
                let trace = branch.trace.map(|t| Trace {
                    width: t.width / scale,
                    ..t
                });
                let dots =
                    checkerboard(rgb(if theme::is_dark() { 0x656565 } else { 0xbdbdbd }), 1.);
                let first = bounds.left() + theme::s_4() + theme::s_20() / 2.;
                let indent = super::tree_indent();
                let x = |level| first + indent * level as f32;
                let y = bounds.center().y;
                let top = bounds.top() - theme::s_2(); // sidebar/layout.rs: places_list.gap
                let bottom = bounds.bottom();
                let mut vertical = |level, from, to, line| {
                    if let Some(trace) = trace.filter(|_| line == Line::Trace) {
                        window.paint_quad(fill(
                            Bounds::new(
                                point(x(level) - trace.width / 2., from),
                                size(trace.width, to - from),
                            ),
                            trace.color,
                        ));
                        if trace.width <= pixel {
                            return;
                        }
                    }
                    window.paint_quad(fill(
                        Bounds::new(point(x(level) - pixel / 2., from), size(pixel, to - from)),
                        dots,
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
                    left = x(depth - 1);
                }
                let icon = x(depth) + theme::s_20() / 2. + theme::s_4();
                // The trace turns at the expander, not at the folder icon. The dotted
                // branch continues to the icon, including inside the current node's frame.
                if depth > 0
                    && branch.turn
                    && let Some(trace) = trace
                {
                    let w = trace.width;
                    let end = if current {
                        x(depth) - node_frame() / 2.
                    } else {
                        x(depth)
                    };
                    window.paint_quad(fill(
                        Bounds::new(
                            point(left - w / 2., y - w / 2.),
                            size(end - left + w / 2., w),
                        ),
                        trace.color,
                    ));
                }
                window.paint_quad(fill(
                    Bounds::new(point(left, y - pixel / 2.), size(icon - left, pixel)),
                    dots,
                ));
                if current && let Some(trace) = trace {
                    window.paint_quad(gpui::quad(
                        Bounds::centered_at(point(x(depth), y), size(node_frame(), node_frame())),
                        px(0.),
                        theme::clear(),
                        pixel,
                        trace.color,
                        gpui::BorderStyle::Solid,
                    ));
                }
            },
        )
        .absolute()
        .inset_0()
    }
}

fn node_frame() -> Pixels {
    theme::scaled_px(14.)
}

/// Keep the existing 20 px hit target, with a small square centered on the guide junction.
pub(super) fn expander(expanded: bool, mark: Option<Rgba>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let dark = theme::is_dark();
            let ink = rgb(if dark { 0x101820 } else { 0xffffff });
            let face = mark.unwrap_or_else(|| rgb(if dark { 0xb2c4d9 } else { 0x8ca0bb }));
            let center = bounds.center();
            let side = theme::scaled_px(7.);
            window.paint_quad(fill(Bounds::centered_at(center, size(side, side)), face));
            let len = theme::scaled_px(4.);
            let w = px(1. / window.scale_factor());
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
        let siblings = Branch::default().children(3, Some(1));
        let first = siblings(0);
        assert!(!first.turn);
        assert_eq!(first.below, Some(Line::Trace));
        let nested = first.children(2, None)(0).children(1, None)(0);
        let inner = nested.outer.as_deref().unwrap();
        assert_eq!((inner.level, inner.line), (1, Line::Dots));
        let outer = inner.outer.as_deref().unwrap();
        assert_eq!((outer.level, outer.line), (0, Line::Trace));

        let target = siblings(1);
        assert!(target.turn);
        assert_eq!(target.below, Some(Line::Dots));
        let selected = target.children(1, Some(0))(0);
        assert!(selected.turn);
        assert_eq!(selected.below, None);
        assert_eq!(selected.outer.as_deref().unwrap().line, Line::Dots);

        let last = siblings(2);
        assert!(!last.turn);
        assert_eq!(last.below, None);
        assert!(last.children(1, None)(0).outer.is_none());
    }

    #[test]
    fn trace_color_and_width_overrides_do_not_disable_ordinary_guides() {
        let mut style = Style::default();
        style.values.insert("trace_match_bar".into(), "0".into());
        style.values.insert("trace".into(), "#123456".into());
        style.values.insert("trace_width".into(), "4".into());
        let custom = Trace::new(&style, true).unwrap();
        assert_eq!(custom.color, rgb(0x123456));
        assert_eq!(custom.width, px(4.));
        style.values.insert("trace_width".into(), "0".into());
        let root = Branch::root(Trace::new(&style, false));
        assert!(root.trace.is_none());
        let children = root.children(2, None);
        assert_eq!(children(0).below, Some(Line::Dots));
        assert_eq!(children(1).below, None);
    }
}
