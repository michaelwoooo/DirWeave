//! Classic's single, window-wide set of controls. The fields here are editors, not a second
//! navigation or filtering model: both act on the Explorer that owns the active file list.

mod buttons;
mod rows;

use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EntityId, FocusHandle, Focusable, KeyDownEvent,
    MouseButton, MouseDownEvent, ScrollHandle, Subscription, Window, div, prelude::*, relative,
    svg,
};
use rust_i18n::t;

use self::buttons::Button;
use super::{TooltipBelowExt as _, Workspace};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::explorer::scope::Scope;
use crate::settings::SettingsStore;
use crate::text_input::{InputEvent, TextInput};
use crate::theme;

pub(super) struct Bar {
    address: Entity<TextInput>,
    // Focus changes on mouse-down, before the click can be distinguished from a drag.
    select_address_on_click: bool,
    filter: Entity<TextInput>,
    owner: EntityId,
    shown: String,
    locale: String,
    /// Menu and toolbar share one keyboard stop. Each button is reached with the arrows.
    focus: FocusHandle,
    buttons: Vec<Button>,
    headings: usize,
    at: usize,
    popup: Option<rows::Popup>,
    scroll: ScrollHandle,
    _subscriptions: [Subscription; 5],
}

impl Bar {
    fn new(owner: EntityId, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let address = cx.new(|cx| TextInput::new(t!("path.placeholder").into_owned(), cx));
        let filter = cx.new(|cx| TextInput::new(t!("classic_bar.filter").into_owned(), cx));
        let focus = cx.focus_handle();
        let subscriptions = [
            cx.subscribe_in(&address, window, Workspace::classic_address_event),
            cx.subscribe_in(&filter, window, Workspace::classic_filter_event),
            cx.on_blur(&address.read(cx).focus_handle(cx), window, |this, _, cx| {
                // In particular don't retain a password typed in a URL, even in Undo.
                if let Some(bar) = &this.classic_bar {
                    bar.address
                        .update(cx, |input, cx| input.set_text(bar.shown.clone(), cx));
                }
                cx.notify();
            }),
            cx.on_blur(&filter.read(cx).focus_handle(cx), window, |_, _, cx| {
                cx.notify()
            }),
            cx.on_blur(&focus, window, |this, _, cx| {
                if let Some(bar) = &mut this.classic_bar {
                    bar.popup = None;
                }
                cx.notify();
            }),
        ];
        Self {
            address,
            select_address_on_click: false,
            filter,
            owner,
            shown: String::new(),
            locale: rust_i18n::locale().to_string(),
            focus,
            buttons: Vec::new(),
            headings: 0,
            at: 0,
            popup: None,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    fn sync(&mut self, workspace: &Workspace, window: &Window, cx: &mut App) {
        let view = workspace.active_view();
        let e = view.read(cx);
        let shown = e.display_path().map_or_default(arke_core::path::shown_text);
        let moved = self.owner != view.entity_id() || shown != self.shown;
        let query = if e.scope() == Scope::Here || e.branch_view_active() {
            e.query.as_str()
        } else {
            ""
        };
        // A pane change also clears the other pane's undo history, even for equal strings.
        // Don't reset the caret or discard a pending IME composition on a list redraw.
        if moved
            || (!self.filter.read(cx).focus_handle(cx).is_focused(window)
                && self.filter.read(cx).text() != query)
        {
            let query = query.to_owned();
            self.filter
                .update(cx, |input, cx| input.set_text(query, cx));
        }
        if moved {
            self.owner = view.entity_id();
            self.shown = shown;
            self.address
                .update(cx, |input, cx| input.set_text(self.shown.clone(), cx));
            self.popup = None;
        }
        let locale = rust_i18n::locale();
        if self.locale != &*locale {
            self.locale = locale.to_string();
            self.address.update(cx, |input, cx| {
                input.set_placeholder(t!("path.placeholder").into_owned(), cx)
            });
            self.filter.update(cx, |input, cx| {
                input.set_placeholder(t!("classic_bar.filter").into_owned(), cx)
            });
        }
    }
}

impl Workspace {
    pub(super) fn render_classic_bar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = self.active_view().entity_id();
        let mut bar = self
            .classic_bar
            .take()
            .unwrap_or_else(|| Bar::new(owner, window, cx));
        bar.sync(self, window, cx);
        let split = self.classic_dual() || self.active_view().read(cx).pane.split;
        let store = SettingsStore::global(cx);
        let settings = &store.read(cx).settings;
        bar.arrange(
            settings,
            split,
            self.tabs[self.active].is_split(),
            self.edit.as_ref(),
        );
        let page = self.classic_page(cx);
        if page {
            // Page search and navigation belong to the page, not to the covered folder.
            let mut ix = 0;
            bar.buttons.retain(|button| {
                ix += 1;
                ix <= bar.headings || button.action.enabled(self, cx)
            });
            if bar.at >= bar.buttons.len() {
                bar.at = 0;
                bar.popup = None;
            }
        }
        if bar.popup.is_some() {
            super::tooltips::note_menu_open(window, true);
        }
        let rows = bar.rows(self, split, window, cx);
        let fields = (!page).then(|| bar.fields(window, cx));
        let element = div()
            .id("classic-bar")
            .debug_selector(|| "classic-bar".to_owned())
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .text_size(theme::fs_12())
            .line_height(relative(theme::LH_TIGHT))
            .border_b_1()
            .border_color(theme::line_strong())
            .key_context("Explorer")
            .on_key_down(cx.listener(Self::classic_bar_key))
            .children(rows)
            .children(fields)
            .into_any_element();
        self.classic_bar = Some(bar);
        element
    }

    pub(super) fn focus_classic_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(bar) = &self.classic_bar {
            bar.address.update(cx, TextInput::select_all_text);
            window.focus(&bar.address.read(cx).focus_handle(cx), cx);
            cx.notify();
        }
    }

    pub(super) fn focus_classic_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(bar) = &self.classic_bar {
            bar.filter.update(cx, TextInput::select_all_text);
            window.focus(&bar.filter.read(cx).focus_handle(cx), cx);
            cx.notify();
        }
    }

    fn classic_address_event(
        &mut self,
        input: &Entity<TextInput>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page_shown() || matches!(event, InputEvent::Changed) || !self.classic_current() {
            return;
        }
        let text = input.read(cx).committed_text();
        self.focus_active(window, cx);
        if matches!(event, InputEvent::Confirm) && !text.trim().is_empty() {
            self.active_view()
                .update(cx, |e, cx| e.classic_confirm_path(text, window, cx));
        }
        cx.notify();
    }

    fn classic_current(&self) -> bool {
        theme::classic()
            && self.edit.is_none()
            && (!self.page_shown() || self.settings_open() || self.welcome_open())
            && self
                .classic_bar
                .as_ref()
                .is_some_and(|bar| bar.owner == self.active_view().entity_id())
    }

    fn classic_filter_event(
        &mut self,
        input: &Entity<TextInput>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page_shown() || !self.classic_current() {
            return;
        }
        match event {
            InputEvent::Changed => {
                let text = input.read(cx).committed_text();
                self.active_view()
                    .update(cx, |e, cx| e.classic_set_filter(text, window, cx));
            }
            InputEvent::Cancel => {
                self.clear_classic_filter(window, cx);
                self.focus_active(window, cx);
            }
            InputEvent::Confirm => self.focus_active(window, cx),
        }
        cx.notify();
    }

    fn clear_classic_filter(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(bar) = &self.classic_bar {
            bar.filter.update(cx, |input, cx| input.set_text("", cx));
        }
        let e = self.active_view().read(cx);
        if e.scope() == Scope::Here || e.branch_view_active() {
            self.active_view()
                .update(cx, |e, cx| e.classic_set_filter(String::new(), window, cx));
        }
    }

    /// Tab walks the two fields and the button strip. The next stop outside it is the live list.
    fn classic_bar_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = &self.classic_bar else { return };
        let key = &event.keystroke;
        let m = key.modifiers;
        if m.control || m.alt || m.platform {
            return;
        }
        let address = bar.address.read(cx).focus_handle(cx).is_focused(window);
        let filter = bar.filter.read(cx).focus_handle(cx).is_focused(window);
        if key.key == "tab" && self.page_shown() {
            self.focus_active(window, cx);
        } else if key.key == "tab" {
            match (address, filter, m.shift) {
                (true, _, false) => self.focus_classic_filter(window, cx),
                (true, _, true) if !bar.buttons.is_empty() => self.focus_classic_menu(window, cx),
                (_, true, true) | (false, false, false) => self.focus_classic_path(window, cx),
                _ => self.focus_active(window, cx),
            }
        } else if filter && key.key == "down" && !m.shift {
            self.focus_active(window, cx);
        } else if bar.focus.is_focused(window) && !m.shift {
            self.classic_button_key(&key.key, window, cx);
        } else {
            return;
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Bar {
    fn fields(&self, window: &Window, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
        let target = (window.viewport_size().width * 0.27).min(theme::scaled_px(310.));
        let field = |id: &'static str, input: &Entity<TextInput>, icon, tip: String| {
            let focus = input.read(cx).focus_handle(cx);
            let focused = focus.is_focused(window);
            let address = input == &self.address;
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .relative()
                .flex()
                .items_center()
                .gap(theme::s_4())
                .h(theme::h_ctl_xs())
                .min_w_0()
                .px(theme::s_4())
                .bg(theme::surface())
                .border_1()
                .border_color(if focused {
                    theme::signal()
                } else {
                    theme::line_strong()
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        if address && let Some(bar) = &mut this.classic_bar {
                            bar.select_address_on_click =
                                !focused && event.click_count == 1 && !event.modifiers.modified();
                        }
                        window.focus(&focus, cx);
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id("field-icon")
                        .relative()
                        .flex_none()
                        .tooltip_below(tip)
                        .child(crate::assets::tinted(
                            icon,
                            theme::icon(),
                            theme::text_muted(),
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(input.clone()),
                )
        };
        let path = field(
            "classic-address",
            &self.address,
            Icon::Folder,
            crate::commands::with_key(t!("cmd.focus_path_bar"), "focus_path_bar", cx),
        )
        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
            if let Some(bar) = &mut this.classic_bar
                && std::mem::take(&mut bar.select_address_on_click)
                && crate::xy_style::current().flag("address_select_all", true)
                && bar.address.read(cx).focus_handle(cx).is_focused(window)
                && bar.address.read(cx).selection().is_empty()
            {
                bar.address.update(cx, TextInput::select_all_text);
            }
        }))
        .flex_1();
        let filter = field(
            "classic-filter",
            &self.filter,
            Icon::Search,
            t!(
                "key.with",
                label = t!("classic_bar.filter"),
                shortcut = "Ctrl+J"
            )
            .into_owned(),
        )
        .w(target)
        .flex_none()
        .when(!self.filter.read(cx).text().is_empty(), |d| {
            d.child(
                div()
                    .id("classic-clear-filter")
                    .relative()
                    .flex_none()
                    .cursor_pointer()
                    .a11y_button(t!("filter.clear_all").into_owned())
                    .tooltip_below(t!("filter.clear_all").into_owned())
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.clear_classic_filter(window, cx);
                        this.focus_classic_filter(window, cx);
                    }))
                    .child(
                        svg()
                            .path(Icon::Close.path())
                            .size(theme::icon())
                            .text_color(theme::text_muted()),
                    ),
            )
        });
        div()
            .id("classic-fields")
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .px(theme::s_4())
            .py(theme::s_2())
            .gap(theme::s_4())
            .child(path)
            .child(filter)
    }
}
