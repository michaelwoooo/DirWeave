//! One keyboard cursor over the menu titles and the toolbar. A dropdown is attached to its
//! button so it follows window resizes; deferred drawing lets it escape the scrolling row.

use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyElement, Bounds, ClickEvent, Context, MouseButton, MouseDownEvent, Pixels, ScrollHandle,
    Window, anchored, canvas, deferred, div, prelude::*, px, svg,
};
use rust_i18n::t;

use super::buttons::{self, Action, Button, HEADINGS};
use super::{Bar, Workspace};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::layout::{
    self,
    marks::{self, Mark},
};
use crate::settings::{Settings, SettingsStore};
use crate::theme;
use crate::workspace::{TooltipBelowExt as _, edit_layout::Editor};

pub(super) struct Popup {
    rows: Vec<Button>,
    trigger: Rc<Cell<Bounds<Pixels>>>,
    at: usize,
    scroll: ScrollHandle,
}

/// Skip disabled entries, including at either edge. Empty and fully disabled rows have no stop.
fn step(
    items: &[Button],
    from: Option<usize>,
    forward: bool,
    enabled: impl Fn(Action) -> bool,
) -> Option<usize> {
    let n = items.len();
    let start = from.map_or(if forward { 0 } else { n.saturating_sub(1) }, |at| {
        if forward {
            at + 1
        } else {
            at + n.saturating_sub(1)
        }
    });
    (0..n)
        .map(|ix| (start + if forward { ix } else { n - ix }) % n)
        .find(|&ix| enabled(items[ix].action))
}

impl Workspace {
    /// The drag copy must span the full slot even when grabbed by the last View button.
    pub(in crate::workspace) fn classic_drag_icons(&self, item: layout::Item) -> Vec<Icon> {
        self.classic_bar
            .iter()
            .flat_map(|bar| &bar.buttons)
            .filter(|button| button.item == Some(item))
            .map(|button| button.action.icon())
            .collect()
    }

    pub(in crate::workspace) fn focus_classic_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = &self.classic_bar else { return };
        if let Some(at) = step(&bar.buttons, None, true, |a| a.enabled(self, cx)) {
            self.classic_pick(at, bar.headings > 0, window, cx);
        } else {
            self.focus_classic_path(window, cx);
        }
    }

    pub(in crate::workspace) fn quick_access_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.classic_bar.as_ref().and_then(|bar| {
            bar.buttons
                .iter()
                .position(|b| b.action == Action::Drop(buttons::Menu::QuickAccess))
        });
        if let Some(at) = at {
            self.classic_pick(at, true, window, cx);
        } else {
            self.run_quick(crate::workspace::catalog::Quick::Catalog, window, cx);
        }
    }

    fn classic_pick(&mut self, at: usize, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(button) = self
            .classic_bar
            .as_ref()
            .and_then(|bar| bar.buttons.get(at))
        else {
            return;
        };
        let action = button.action;
        if !action.enabled(self, cx) {
            return;
        }
        let popup = if open && let Action::Drop(menu) = action {
            let rows = menu.rows(self.active_view().read(cx));
            let at = step(&rows, None, true, |a| a.enabled(self, cx)).unwrap_or(0);
            Some(Popup {
                rows,
                trigger: Rc::default(),
                at,
                scroll: ScrollHandle::new(),
            })
        } else {
            None
        };
        if let Some(bar) = &mut self.classic_bar {
            bar.popup = popup;
            bar.at = at;
            if at >= bar.headings {
                bar.scroll.scroll_to_item(at - bar.headings);
            }
            window.focus(&bar.focus, cx);
            cx.notify();
        }
    }

    fn classic_press(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = &self.classic_bar else { return };
        let Some(button) = bar.buttons.get(at) else {
            return;
        };
        if matches!(button.action, Action::Drop(_)) {
            if bar.at == at && bar.popup.is_some() {
                self.focus_active(window, cx);
            } else {
                self.classic_pick(at, true, window, cx);
            }
        } else {
            self.classic_run(button.action, window, cx);
        }
    }

    pub(super) fn classic_button_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = &self.classic_bar else { return };
        match key {
            "escape" => self.focus_active(window, cx),
            "space" | "enter" => {
                if let Some(menu) = &bar.popup {
                    if let Some(row) = menu.rows.get(menu.at) {
                        self.classic_run(row.action, window, cx);
                    }
                } else {
                    self.classic_press(bar.at, window, cx);
                }
            }
            "up" | "down" | "home" | "end" if bar.popup.is_some() => {
                let next = bar.popup.as_ref().and_then(|menu| {
                    let from = matches!(key, "up" | "down").then_some(menu.at);
                    step(&menu.rows, from, matches!(key, "down" | "home"), |a| {
                        a.enabled(self, cx)
                    })
                });
                if let Some(ix) = next
                    && let Some(menu) = self.classic_bar.as_mut().and_then(|bar| bar.popup.as_mut())
                {
                    menu.at = ix;
                    menu.scroll.scroll_to_item(ix);
                }
            }
            "down" if bar.at < bar.headings && bar.buttons.len() > bar.headings => {
                if let Some(ix) = step(&bar.buttons[bar.headings..], None, true, |a| {
                    a.enabled(self, cx)
                }) {
                    self.classic_pick(bar.headings + ix, false, window, cx);
                }
            }
            "down" | "up" => self.classic_pick(bar.at, true, window, cx),
            "left" | "right" | "home" | "end" => {
                let from = matches!(key, "left" | "right").then_some(bar.at);
                if let Some(ix) = step(&bar.buttons, from, matches!(key, "right" | "home"), |a| {
                    a.enabled(self, cx)
                }) {
                    self.classic_pick(ix, ix < bar.headings && bar.popup.is_some(), window, cx);
                }
            }
            _ => {}
        }
    }
}

fn menu_height() -> Pixels {
    theme::h_ctl_xs().max(theme::fs_controls(theme::fs_14()) * 1.45)
}

impl Bar {
    pub(super) fn arrange(
        &mut self,
        settings: &Settings,
        split: bool,
        pair_tools: bool,
        edit: Option<&Editor>,
    ) {
        self.buttons.clear();
        if settings.classic_menu {
            self.buttons.extend(HEADINGS.map(|menu| Button {
                action: Action::Drop(menu),
                line: false,
                item: None,
            }));
        }
        self.headings = self.buttons.len();
        // A hidden toolbar comes back just for arranging its contents.
        if settings.classic_toolbar || edit.is_some() {
            self.buttons
                .extend(buttons::toolbar(settings, split, pair_tools, edit));
        }
        if edit.is_some() {
            self.popup = None;
        }
        if self.at >= self.buttons.len() {
            self.at = 0;
            self.popup = None;
        }
    }

    pub(super) fn rows(
        &self,
        workspace: &Workspace,
        split: bool,
        window: &Window,
        cx: &mut Context<Workspace>,
    ) -> Option<AnyElement> {
        if self.buttons.is_empty() {
            return None;
        }
        let held = self.focus.is_focused(window);
        let row = |id: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .w_full()
                .flex()
                .flex_none()
                .items_center()
                .px(theme::s_4())
                .border_b_1()
                .border_color(theme::line())
        };
        let headings = (self.headings > 0).then(|| {
            row("classic-menu")
                .role(gpui::Role::MenuBar)
                .h(menu_height())
                .children(
                    (0..self.headings).map(|ix| self.button(ix, workspace, split, window, cx)),
                )
        });
        let toolbar = (self.buttons.len() > self.headings).then(|| {
            let toolbar =
                row("classic-toolbar").a11y(gpui::Role::Toolbar, t!("a11y.toolbar").into_owned());
            if workspace.edit.is_some() {
                // The editor occludes the scroll area: wrap whole groups rather than leave
                // some handles out of reach or split a region between two rows.
                return toolbar
                    .flex_wrap()
                    .py(theme::s_2())
                    .children(self.edit_groups(workspace, split, window, cx));
            }
            toolbar
                .h(theme::h_ctl_xs() + theme::s_4())
                .overflow_x_scroll()
                .track_scroll(&self.scroll)
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.classic_run(Action::Command("edit_layout"), window, cx);
                        cx.stop_propagation();
                    }),
                )
                .children(
                    (self.headings..self.buttons.len())
                        .map(|ix| self.button(ix, workspace, split, window, cx)),
                )
        });
        Some(
            div()
                .id("classic-command-rows")
                .font_family(theme::controls_font())
                .text_size(theme::fs_controls(theme::fs_14()))
                .flex()
                .flex_col()
                .flex_none()
                .w_full()
                .when(held, |d| d.track_focus(&self.focus))
                .children(headings)
                .children(toolbar)
                .into_any_element(),
        )
    }

    /// Mark each movable item once, around all its commands but not the group divider.
    fn edit_groups(
        &self,
        workspace: &Workspace,
        split: bool,
        window: &Window,
        cx: &mut Context<Workspace>,
    ) -> Vec<gpui::Div> {
        let store = SettingsStore::global(cx);
        let mut ix = self.headings;
        let mut groups = Vec::new();
        for group in self.buttons[self.headings..].chunk_by(|_, next| !next.line) {
            let mut row = div()
                .flex()
                .flex_none()
                .items_center()
                .h(theme::h_ctl_xs())
                .when(group[0].line, |d| d.child(Self::divider()));
            for slot in group.chunk_by(|a, b| a.item == b.item) {
                let buttons = div().flex().flex_none().h_full().children(
                    (ix..ix + slot.len()).map(|i| self.button(i, workspace, split, window, cx)),
                );
                ix += slot.len();
                row = row.child(if let Some(item) = slot[0].item {
                    let hidden = layout::is_hidden(item, &store.read(cx).settings);
                    marks::mark(buttons, Mark::Item(item)).when(hidden, |d| d.opacity(0.35))
                } else {
                    buttons.opacity(0.55)
                });
            }
            groups.push(row);
        }
        groups
    }

    fn divider() -> gpui::Div {
        div()
            .w(px(1.))
            .h(theme::s_16())
            .mx(theme::s_4())
            .bg(theme::line_strong())
    }

    fn button(
        &self,
        ix: usize,
        workspace: &Workspace,
        split: bool,
        window: &Window,
        cx: &mut Context<Workspace>,
    ) -> AnyElement {
        let Button {
            action,
            line,
            item: piece,
        } = self.buttons[ix];
        let title = ix < self.headings;
        let editing = workspace.edit.is_some();
        let enabled = !editing && action.enabled(workspace, cx);
        let current = self.at == ix && self.focus.is_focused(window);
        let open = current && self.popup.is_some();
        let store = SettingsStore::global(cx);
        let checked = action.checked(
            workspace.active_view().read(cx),
            &store.read(cx).settings,
            split,
        );
        let label = action.label(split);
        let mut item = div()
            .id(("classic-item", ix))
            .debug_selector(move || match action {
                Action::Command(id) => format!("classic-tool-{id}"),
                _ => format!("classic-tool-{action:?}"),
            })
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .a11y(
                if title {
                    gpui::Role::MenuItem
                } else {
                    gpui::Role::Button
                },
                label.clone(),
            )
            .a11y_disabled(!enabled)
            .when(matches!(action, Action::Drop(_)), |d| d.aria_expanded(open))
            .when(current, |d| {
                d.bg(theme::signal_wash())
                    .when(!open, |d| d.aria_active_descendant())
            })
            .when(checked && !current, |d| {
                d.bg(theme::signal_wash())
                    .aria_toggled(crate::a11y::toggled(true))
            })
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(theme::wash_strong()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.classic_press(ix, window, cx);
                        cx.stop_propagation();
                    }))
            });
        if title {
            item = item
                .h_full()
                .px(theme::s_8())
                .whitespace_nowrap()
                .child(label)
                .when(
                    self.popup.is_some() && self.at < self.headings && !current,
                    |d| {
                        d.on_hover(cx.listener(move |this, over: &bool, window, cx| {
                            if *over && this.classic_bar.as_ref().is_some_and(|b| b.popup.is_some())
                            {
                                this.classic_pick(ix, true, window, cx);
                            }
                        }))
                    },
                );
        } else {
            let tip_label = match action {
                Action::Command("open_control_panel") => {
                    t!("classic_bar.open_control_panel").into_owned()
                }
                _ => label,
            };
            let tip = match action.key(cx) {
                Some(key) => t!("key.with", label = tip_label, shortcut = key).into_owned(),
                None => tip_label,
            };
            let color = match action {
                _ if !enabled && !(editing && piece.is_some()) => theme::text_disabled(),
                Action::Command("delete") => theme::danger(),
                Action::Command(
                    "go_back" | "go_forward" | "go_up" | "new_folder" | "open_control_panel",
                ) => theme::signal(),
                _ if checked => theme::signal(),
                _ => theme::text(),
            };
            item = item
                .size(theme::h_ctl_xs())
                .rounded(theme::s_2())
                .tooltip_below(tip)
                .child(crate::assets::tinted(action.icon(), theme::icon(), color));
        }
        let height = if title {
            menu_height()
        } else {
            theme::h_ctl_xs() + theme::s_2()
        };
        if let Some(popup) = self.popup.as_ref().filter(|_| open) {
            let trigger = Rc::clone(&popup.trigger);
            item = item.child(
                canvas(move |bounds, _, _| trigger.set(bounds), |_, (), _, _| {})
                    .absolute()
                    .inset_0()
                    .size_full(),
            );
        }
        let panel = self.popup.as_ref().filter(|_| open).map(|popup| {
            div().absolute().left_0().top(height).child(
                deferred(
                    anchored()
                        .snap_to_window_with_margin(theme::s_4())
                        .child(popup.panel(workspace, split, window, cx)),
                )
                .with_priority(2),
            )
        });
        div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h_full()
            .when(line && !editing, |d| d.child(Self::divider()))
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .h_full()
                    .child(item)
                    .children(panel),
            )
            .into_any_element()
    }
}

impl Popup {
    fn panel(
        &self,
        workspace: &Workspace,
        split: bool,
        window: &Window,
        cx: &mut Context<Workspace>,
    ) -> AnyElement {
        let store = SettingsStore::global(cx);
        let settings = &store.read(cx).settings;
        let view = workspace.active_view().read(cx);
        let rows =
            self.rows
                .iter()
                .copied()
                .enumerate()
                .map(|(ix, Button { action, line, .. })| {
                    let enabled = action.enabled(workspace, cx);
                    let checked = action.checked(view, settings, split);
                    let label = action.menu_label(split);
                    let mark = ix == self.at;
                    let item = div()
                        .id(("classic-command", ix))
                        .debug_selector(move || format!("classic-command-{action:?}"))
                        .a11y_menu_item(label.clone(), enabled, checked, mark)
                        .flex()
                        .items_center()
                        .gap(theme::s_6())
                        .h(menu_height())
                        .px(theme::s_6())
                        .whitespace_nowrap()
                        .when(!enabled, |d| d.text_color(theme::text_disabled()))
                        .when(mark, |d| d.bg(theme::signal_wash()))
                        .when(enabled, |d| {
                            d.cursor_pointer()
                                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                                    if *over
                                        && let Some(menu) =
                                            this.classic_bar.as_mut().and_then(|b| b.popup.as_mut())
                                        && menu.at != ix
                                    {
                                        menu.at = ix;
                                        cx.notify();
                                    }
                                }))
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.classic_run(action, window, cx);
                                    cx.stop_propagation();
                                }))
                        })
                        .child(div().size(theme::icon()).flex_none().when(checked, |d| {
                            d.child(
                                svg()
                                    .path(Icon::Check.path())
                                    .size(theme::icon())
                                    .text_color(theme::signal()),
                            )
                        }))
                        .child(div().flex_1().min_w_0().truncate().child(label))
                        .children(action.key(cx).map(|key| {
                            div()
                                .flex_none()
                                .text_size(theme::fs_controls(theme::fs_12()))
                                .text_color(theme::text_muted())
                                .child(key)
                        }));
                    div()
                        .flex_none()
                        .when(line, |d| {
                            d.py(theme::s_2()).border_t_1().border_color(theme::line())
                        })
                        .child(item)
                });
        div()
            .id("classic-popup")
            .debug_selector(|| "classic-popup".to_owned())
            .role(gpui::Role::Menu)
            .occlude()
            .flex()
            .flex_col()
            .p(theme::s_2())
            .w(theme::scaled_px(298.).min(window.viewport_size().width - theme::s_8()))
            .max_h(window.viewport_size().height - theme::s_8())
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .bg(theme::overlay())
            .border_1()
            .border_color(theme::line_strong())
            .shadow(theme::elev_float())
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                if this.classic_bar.as_ref().is_some_and(|bar| {
                    bar.focus.is_focused(window)
                        && bar
                            .popup
                            .as_ref()
                            .is_some_and(|popup| !popup.trigger.get().contains(&event.position))
                }) {
                    this.focus_active(window, cx);
                    cx.notify();
                }
            }))
            .children(rows)
            .into_any_element()
    }
}
