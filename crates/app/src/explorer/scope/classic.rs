//! The Classic search options occupy rows in the window, not a flyout over the list.
//! The query, panel cursor, focus handle and menu are the same as in the title bar.

use arke_core::index_query::{self as iq, Facet};
use gpui::{AnyElement, Context, Div, Pixels, Role, Window, div, prelude::*};
use rust_i18n::t;

use super::{Explorer, PANEL_CONTEXT, PanelItem, Scope, index_controls, index_status_text};
use crate::a11y::A11yExt as _;
use crate::explorer::{filters, top_bar::text_width};
use crate::theme;
use crate::workspace::TooltipBelowExt as _;

/// Keep both labels on the same left edge. On a narrow window the path and the
/// three dropdowns each get their own line; their companions go on the next.
#[derive(Clone, Copy)]
struct Columns {
    label: Pixels,
    stacked: bool,
}

impl Columns {
    fn new(width: Pixels, window: &Window) -> Self {
        let mut label = theme::scaled_px(52.);
        for name in [t!("scope.section"), t!("filter.section")] {
            let measured = text_width(&name, theme::fs_13(), theme::FW_STRONG, window);
            label = label.max(measured.ceil() + theme::s_8());
        }
        Self {
            label,
            stacked: width - label < theme::scaled_px(600.),
        }
    }

    fn row(self, label: String, first: Div, second: Div) -> Div {
        let first = div()
            .flex()
            .items_center()
            .gap(theme::s_8())
            .flex_1()
            .min_w_0()
            .when(!self.stacked, |d| {
                d.max_w(self.label + theme::s_8() + theme::scaled_px(425.))
            })
            .child(
                div()
                    .w(self.label)
                    .flex_none()
                    .whitespace_nowrap()
                    .font_weight(theme::FW_STRONG)
                    .text_color(theme::heading_ink())
                    .child(label),
            )
            .child(first.flex_1().min_w_0());
        div()
            .flex()
            .gap(if self.stacked {
                theme::s_6()
            } else {
                theme::s_12()
            })
            .when(self.stacked, |d| d.flex_col())
            .child(if self.stacked {
                first.flex_none()
            } else {
                first
            })
            .child(if self.stacked {
                second
            } else {
                second.flex_1().min_w_0()
            })
    }
}

impl Explorer {
    pub(in crate::explorer) fn classic_search_options(
        &self,
        width: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let layout = Columns::new(width, window);
        let keyboard = self.panel.focus.is_focused(window);
        let cursor =
            (keyboard && self.panel.menu.is_none()).then(|| self.panel_at(&self.panel_rows(cx)));
        let choices = self
            .classic_scope_choices(cursor, cx)
            .when(!layout.stacked, |d| d.max_w(theme::scaled_px(410.)));
        let actions = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(theme::s_8())
            .child(self.classic_contents(cursor, cx))
            .children(
                self.clear_filters_action(cursor, cx)
                    .map(|d| d.text_color(theme::signal())),
            );
        let panel = div()
            .id("search-panel")
            .debug_selector(|| "classic-search-options".to_owned())
            .key_context(PANEL_CONTEXT)
            .track_focus(&self.panel.focus)
            .a11y(Role::Group, t!("search.panel"))
            .relative()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .text_size(theme::fs_13())
            .child(filters::panel_measure(&self.panel.geometry))
            .child(layout.row(
                t!("scope.section").into_owned(),
                self.classic_location(cursor, cx),
                choices,
            ))
            .child(
                div()
                    .id("filter-group")
                    .a11y(Role::Group, t!("filter.section"))
                    .child(layout.row(
                        t!("filter.section").into_owned(),
                        self.classic_facets(cursor, cx),
                        actions,
                    )),
            )
            .child(self.classic_conditions(keyboard, layout.stacked))
            // Last for both painting and hit testing, including over the stacked controls.
            .children(self.render_filter_menu(keyboard, true, cx));
        let panel = Self::bind_panel_actions(panel, cx);
        if self.panel.menu.is_some() {
            // Paint over the file list without taking the panel out of layout.
            // Deferring the listbox alone would separate its active descendant
            // from the panel's focus handle in the accessibility tree.
            gpui::deferred(panel).with_priority(2).into_any_element()
        } else {
            panel.into_any_element()
        }
    }

    /// The effective root, including "Search in this folder". This is a readout,
    /// not an editable location or an extra dropdown.
    fn classic_location(&self, cursor: Option<PanelItem>, cx: &mut Context<Self>) -> Div {
        let scope = self.scope();
        let location = match scope {
            Scope::Computer => {
                index_status_text(cx).unwrap_or_else(|| t!("scope.computer_off").into_owned())
            }
            Scope::Here | Scope::Subfolders => {
                let within = if scope == Scope::Subfolders {
                    self.search.within.as_deref()
                } else {
                    None
                };
                within
                    .or_else(|| self.display_path())
                    .map_or_else(|| scope.label().into_owned(), arke_core::path::shown_text)
            }
        };
        div()
            .flex()
            .items_center()
            .gap(theme::s_4())
            .child(
                div()
                    .id("classic-search-location")
                    .debug_selector(|| "classic-search-location".to_owned())
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .h(theme::h_bar())
                    .px(theme::s_8())
                    .rounded(theme::r_8())
                    .border_1()
                    .border_color(theme::line_strong())
                    .bg(theme::surface())
                    .tooltip_below(location.clone())
                    .child(div().min_w_0().truncate().child(location)),
            )
            .when(scope == Scope::Computer, |d| {
                d.children(index_controls(cursor, cx))
            })
    }

    fn classic_scope_choices(&self, cursor: Option<PanelItem>, cx: &mut Context<Self>) -> Div {
        let choices = Scope::ALL
            .into_iter()
            .zip(Self::scope_keys(cx))
            .map(|(scope, key)| {
                let on = self.scope() == scope;
                let at = cursor == Some(PanelItem::Scope(scope));
                let label = scope.label().into_owned();
                let tip = key.as_ref().map_or_else(
                    || label.clone(),
                    |key| t!("key.with", label = label, shortcut = key).into_owned(),
                );
                Self::scope_choice(scope, on, at, key, cx)
                    .flex_1()
                    .min_w_0()
                    .h(theme::h_bar())
                    .px(theme::s_4())
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_color(theme::line_strong())
                    .bg(theme::surface())
                    .when(on, |d| {
                        d.bg(theme::signal_wash())
                            .border_color(theme::signal_line())
                            .font_weight(theme::FW_STRONG)
                            .text_color(theme::signal())
                    })
                    .when(at, |d| d.shadow(theme::focus_ring()))
                    .cursor_pointer()
                    .hover(|s| s.border_color(theme::signal()))
                    .tooltip_below(tip)
                    .child(div().min_w_0().truncate().child(label))
            });
        div().flex().child(
            div()
                .id("scope-group")
                .debug_selector(|| "scope-group".to_owned())
                .a11y(Role::RadioGroup, t!("scope.section"))
                .flex()
                .flex_1()
                .min_w_0()
                .children(choices),
        )
    }

    fn classic_contents(&self, cursor: Option<PanelItem>, cx: &mut Context<Self>) -> AnyElement {
        let on = iq::has_content_term(&self.query);
        let usable = self.contents_usable();
        let label = t!("filter.contents_tip").into_owned();
        let detail = self
            .contents_unavailable()
            .unwrap_or_else(|| t!("filter.contents_desc"))
            .into_owned();
        let this = cx.entity().downgrade();
        div()
            .id("classic-contents")
            .min_w_0()
            .when(cursor == Some(PanelItem::Contents), |d| {
                d.a11y(Role::Group, label.clone())
                    .aria_description(detail.clone())
                    .aria_active_descendant()
                    .shadow(theme::focus_ring())
            })
            .tooltip_below(detail)
            .child(
                crate::components::Checkbox::new("filter-contents", label.clone(), on)
                    .disabled(!usable)
                    .h(theme::h_bar())
                    .px(theme::s_4())
                    .child(div().min_w_0().truncate().child(label))
                    .on_toggle(move |_, window, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.panel.cursor = PanelItem::Contents;
                            this.toggle_contents(window, cx);
                        });
                    }),
            )
            .into_any_element()
    }

    fn classic_conditions(&self, keyboard: bool, stacked: bool) -> Div {
        let mut active = filters::FACETS
            .into_iter()
            .filter_map(|facet| {
                self.facet_value(facet)
                    .map(|value| format!("{}: {value}", filters::facet_name(facet)))
            })
            .collect::<Vec<_>>();
        if self.branch_view_active() {
            active.insert(0, self.branch_label().to_owned());
        }
        if let Some(content) = self.facet_value(Facet::Content) {
            active.push(content);
        }
        let hint = if keyboard {
            t!("scope.keys_hint")
        } else if self.nothing_to_search() {
            t!("scope.open_hint")
        } else {
            t!("classic_search.keys")
        };
        div()
            .debug_selector(|| "classic-condition-row".to_owned())
            .flex()
            .gap(theme::s_4())
            .pt(theme::s_6())
            .border_t_1()
            .border_color(theme::line())
            .text_size(theme::fs_12())
            .text_color(theme::heading_ink())
            .when(stacked, |d| d.flex_col())
            .when(!stacked, |d| d.items_center().justify_between())
            .when(!active.is_empty(), |d| {
                let summary =
                    t!("classic_search.active", filters = active.join(" · ")).into_owned();
                d.child(
                    div()
                        .id("classic-conditions")
                        .debug_selector(|| "classic-conditions".to_owned())
                        .min_w_0()
                        .truncate()
                        .text_color(theme::signal())
                        .tooltip_below(summary.clone())
                        .child(summary),
                )
            })
            .when(active.is_empty() && !stacked, |d| {
                let help = match self.scope() {
                    Scope::Here => t!("scope.here_hint"),
                    Scope::Subfolders => self.search_in_name().map_or_else(
                        || t!("scope.subfolders_hint"),
                        |name| t!("scope.search_in_hint", name = name),
                    ),
                    Scope::Computer => t!("scope.contents_unavailable"),
                };
                d.child(div().min_w_0().truncate().child(help.into_owned()))
            })
            .child(div().flex_none().child(hint.into_owned()))
    }
}
