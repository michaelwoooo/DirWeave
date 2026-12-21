//! Classic's single status row follows the active list, including in a two-pane window.

use gpui::{AnyElement, Context, div, prelude::*, px, relative};

use super::Workspace;
use crate::a11y::A11yExt as _;
use crate::theme;

impl Workspace {
    /// Called below the sidebar and panes, not inside either pane's scrollable area.
    pub(super) fn render_classic_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.classic_page(cx) && self.active_view().read(cx).display.status_chip {
            return Some(
                div()
                    .debug_selector(|| "classic-page-status".into())
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(theme::s_24())
                    .gap(theme::s_8())
                    .px(theme::s_8())
                    .border_t_1()
                    .border_color(theme::line_strong())
                    .bg(theme::frame_solid())
                    .text_size(theme::fs_12())
                    .child(crate::build_info::NAME)
                    .child(crate::build_info::DISPLAY_VERSION)
                    .child(div().flex_1())
                    .child(
                        rust_i18n::t!("brand.author", name = crate::build_info::AUTHOR)
                            .into_owned(),
                    )
                    .into_any_element(),
            );
        }
        if self.page_shown() {
            return None;
        }
        let view = self.active_view();
        let pane = view.read(cx);
        if !pane.display.status_chip {
            return None;
        }
        let (info, selection, drive) = pane.classic_status_texts(cx)?;
        let row = div()
            .id("classic-status")
            .debug_selector(|| "classic-status".to_owned())
            .a11y_lazy(gpui::Role::Status, || {
                [
                    Some(info.as_str()),
                    Some(selection.as_str()),
                    drive.as_deref(),
                ]
                .into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
            });
        let (count, calculate) = view.update(cx, |pane, cx| {
            (pane.status_count(info, cx), pane.status_calculate(cx))
        });
        let divider = || {
            div()
                .flex_none()
                .w(px(1.))
                .h(theme::s_16())
                .bg(theme::line_strong())
        };
        let row = row
            .flex()
            .flex_none()
            .w_full()
            .h(theme::s_24())
            .items_center()
            .overflow_hidden()
            .gap(theme::s_8())
            .px(theme::s_8())
            .border_t_1()
            .border_color(theme::line_strong())
            .bg(theme::frame_solid())
            .text_size(theme::fs_12())
            .text_color(theme::text());
        if selection.is_empty() {
            return Some(
                row.child(div().flex_1().min_w_0().child(count))
                    .children(calculate)
                    .into_any_element(),
            );
        }
        Some(
            row.child(
                div()
                    .flex()
                    .min_w(theme::scaled_px(100.))
                    .max_w(relative(0.30))
                    .child(count),
            )
            .child(divider())
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(theme::s_8())
                    .overflow_hidden()
                    .child(
                        div()
                            .id("classic-status-selection")
                            .debug_selector(|| "classic-status-selection".to_owned())
                            .min_w_0()
                            .truncate()
                            .tooltip(super::tooltip(selection.clone()))
                            .child(selection),
                    )
                    .children(calculate),
            )
            .when_some(drive, |d, drive| {
                d.child(divider()).child(
                    div()
                        .id("classic-status-drive")
                        .debug_selector(|| "classic-status-drive".to_owned())
                        .min_w_0()
                        .max_w(relative(0.42))
                        .truncate()
                        .tooltip(super::tooltip(drive.clone()))
                        .child(drive),
                )
            })
            .into_any_element(),
        )
    }
}
