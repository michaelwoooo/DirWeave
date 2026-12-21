//! Settings › Appearance › Layout: the way back to the layout editor and to the built-in
//! arrangement from a place that can't be hidden. "Edit layout" leaves the page and opens the
//! editor, "Reset layout" puts the whole arrangement back at once with an "Undo" line under the
//! row, and every item hidden from the navigation group, the pane bar and the sidebar is listed
//! with a "Show" button (nothing is listed while nothing is hidden).

use std::borrow::Cow;

use gpui::{
    AnyElement, ClickEvent, Context, Entity, Focusable as _, SharedString, Subscription, Window,
    div, prelude::*, rgb,
};
use rust_i18n::t;

use super::rows::{set, sub_row, sub_row_with, title_inset, two_controls};
use super::{Page, SettingsEvent, SettingsPanel};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::components::Button;
use crate::layout::{self, Area, Item};
use crate::settings::{
    Accent, AgePalette, FileColors, LayoutProfile, PaneTone, Settings, SettingsStore,
};
use crate::text_input::{InputEvent, TextInput};
use crate::theme;

pub(super) fn profile(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    let options = [
        (LayoutProfile::Arke, t!("brand.modern")),
        (LayoutProfile::Classic, t!("settings.profile_classic")),
        (LayoutProfile::Custom, t!("settings.custom")),
    ];
    super::rows::card(
        Icon::TabsTop,
        t!("settings.layout_profile"),
        Some(t!("settings.layout_profile_desc")),
        super::rows::choice(
            "layout-profile",
            &options,
            p.s.layout_profiles.active,
            Settings::select_layout_profile,
            p.ui,
        ),
    )
}

pub(super) fn classic_chrome(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    sub_row_with(
        t!("settings.classic_chrome"),
        None,
        super::rows::switch("classic-chrome", p.s.classic_chrome, |s| {
            s.classic_chrome = !s.classic_chrome
        }),
    )
}

pub(super) fn classic_menu(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    sub_row_with(
        t!("settings.classic_menu"),
        None,
        super::rows::switch("classic-menu", p.s.classic_menu, |s| {
            s.classic_menu = !s.classic_menu
        }),
    )
}

pub(super) fn classic_toolbar(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    sub_row_with(
        t!("a11y.toolbar"),
        None,
        super::rows::switch("classic-toolbar", p.s.classic_toolbar, |s| {
            s.classic_toolbar = !s.classic_toolbar
        }),
    )
}

pub(super) fn classic_numbers(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    sub_row_with(
        t!("settings.classic_numbers"),
        None,
        super::rows::switch("classic-numbers", p.s.classic_numbers, |s| {
            s.classic_numbers = !s.classic_numbers
        }),
    )
}

pub(super) fn classic_dividers(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    sub_row_with(
        t!("settings.classic_dividers"),
        None,
        super::rows::switch("classic-dividers", p.s.classic_dividers, |s| {
            s.classic_dividers = !s.classic_dividers
        }),
    )
}

pub(super) fn classic_hover(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    sub_row_with(
        t!("settings.classic_hover"),
        Some(t!("settings.classic_hover_hint")),
        super::rows::switch("classic-hover", p.s.classic_hover, |s| {
            s.classic_hover = !s.classic_hover
        }),
    )
}

pub(super) fn classic_tab_switch(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    sub_row_with(
        t!("settings.classic_tab_switch"),
        Some(t!("settings.classic_keys")),
        super::rows::switch("classic-tab-switch", p.s.classic_tab_switch, |s| {
            s.classic_tab_switch = !s.classic_tab_switch
        }),
    )
}

pub(super) fn file_color_options() -> [(FileColors, Cow<'static, str>); 4] {
    [
        (FileColors::Off, t!("onboarding.off")),
        (FileColors::Types, t!("settings.classic_types")),
        (FileColors::Modified, t!("settings.classic_modified")),
        (FileColors::Highlight, t!("settings.classic_highlight")),
    ]
}

pub(super) fn classic_colors(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    sub_row_with(
        t!("settings.classic_colors"),
        None,
        super::rows::choice(
            "classic-colors",
            &file_color_options(),
            p.s.classic_colors,
            |s, v| s.classic_colors = v,
            p.ui,
        ),
    )
}

pub(super) fn palette_options(current: AgePalette) -> Vec<(AgePalette, Cow<'static, str>)> {
    let mut options = vec![
        (AgePalette::GREEN, t!("accent.green")),
        (AgePalette::BLUE, t!("accent.blue")),
        (AgePalette::PURPLE, t!("accent.purple")),
        (AgePalette::AMBER, t!("accent.amber")),
    ];
    if !options.iter().any(|(pair, _)| *pair == current) {
        options.push((current, t!("settings.custom")));
    }
    options
}

fn age_swatch(palette: AgePalette, i: usize, label: SharedString) -> gpui::Div {
    div()
        .px(theme::s_6())
        .py(theme::s_2())
        .text_size(theme::fs_12())
        .bg(rgb(palette.0[i]))
        .text_color(rgb(palette.ink(i)))
        .child(label)
}

fn age_labels() -> [SharedString; 2] {
    [t!("settings.age_recent"), t!("settings.age_earlier")].map(|s| s.into_owned().into())
}

pub(in crate::workspace) fn age_legend(s: &Settings) -> AnyElement {
    div()
        .debug_selector(|| "welcome-age-legend".to_owned())
        .flex()
        .flex_wrap()
        .items_center()
        .gap(theme::s_8())
        .text_size(theme::fs_12())
        .text_color(theme::text_muted())
        .child(t!("settings.age_palette").into_owned())
        .children(
            age_labels()
                .into_iter()
                .enumerate()
                .map(|(i, label)| age_swatch(s.classic_age_palette, i, label)),
        )
        .into_any_element()
}

pub(super) fn age_palette(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let current = p.s.classic_age_palette;
    let choice = super::rows::choice(
        "classic-age-palette",
        &palette_options(current),
        current,
        |s, v| s.classic_age_palette = v,
        p.ui,
    );
    let editors = age_labels().into_iter().enumerate().map(|(i, label)| {
        let field = crate::components::field(&p.panel.age_inputs[i], p.window, cx)
            .debug_selector(move || ["age-recent-code", "age-earlier-code"][i].to_owned())
            .w(theme::scaled_px(96.))
            .h(theme::h_ctl_sm())
            .text_size(theme::fs_12());
        div()
            .flex()
            .items_center()
            .gap(theme::s_6())
            .child(age_swatch(current, i, label.clone()))
            .when(crate::a11y::active(), |d| {
                d.child(crate::a11y::label_scope(label))
            })
            .child(field)
            .when(crate::a11y::active(), |d| {
                d.child(crate::a11y::end_label_scope())
            })
    });
    div()
        .flex()
        .flex_col()
        .child(sub_row_with(
            t!("settings.age_palette"),
            Some(t!("settings.age_hint")),
            choice,
        ))
        .child(
            div()
                .pl(title_inset())
                .pr(theme::s_16())
                .pb(theme::s_8())
                .flex()
                .flex_wrap()
                .gap(theme::s_12())
                .children(editors),
        )
        .into_any_element()
}

impl SettingsPanel {
    pub(super) fn age_inputs(
        settings: &Settings,
        window: &mut Window,
        subscriptions: &mut Vec<Subscription>,
        cx: &mut Context<Self>,
    ) -> [Entity<TextInput>; 2] {
        std::array::from_fn(|i| {
            let input = cx.new(|cx| {
                let mut input = TextInput::new("#RRGGBB", cx).key_stop();
                input.set_text(Accent::hex(settings.classic_age_palette.0[i]), cx);
                input
            });
            subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |this, input, event, window, cx| {
                    let text = input.read(cx).committed_text();
                    // A partial six-digit code must not apply as shorthand until Enter.
                    if (*event == InputEvent::Confirm
                        || (*event == InputEvent::Changed
                            && text.trim().trim_start_matches('#').len() == 6))
                        && let Some(color) = Accent::parse_hex(&text)
                    {
                        set(cx, |s| s.classic_age_palette.0[i] = color);
                    }
                    if matches!(event, InputEvent::Confirm | InputEvent::Cancel) {
                        window.focus(&this.focus, cx);
                    }
                },
            ));
            subscriptions.push(
                cx.on_blur(&input.focus_handle(cx), window, |this, window, cx| {
                    this.sync_age_inputs(window, cx);
                }),
            );
            input
        })
    }

    pub(super) fn sync_age_inputs(&self, window: &Window, cx: &mut Context<Self>) {
        let pair = SettingsStore::global(cx)
            .read(cx)
            .settings
            .classic_age_palette;
        for (input, color) in self.age_inputs.iter().zip(pair.0) {
            if !input.focus_handle(cx).is_focused(window) {
                let code = Accent::hex(color);
                if input.read(cx).text() != code {
                    input.update(cx, |input, cx| input.set_text(code, cx));
                }
            }
        }
    }
}

pub(super) fn classic_tone(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    sub_row_with(
        t!("settings.classic_tone"),
        None,
        super::rows::choice(
            "classic-tone",
            &[
                (PaneTone::Sides, t!("settings.classic_sides")),
                (PaneTone::Copper, t!("settings.classic_copper")),
                (PaneTone::Blue, t!("accent.blue")),
                (PaneTone::Green, t!("accent.green")),
                (PaneTone::Gray, t!("settings.theme_gray")),
            ],
            p.s.classic_tone,
            |s, v| s.classic_tone = v,
            p.ui,
        ),
    )
}

/// The areas whose hidden items are listed, in the order the menus list them.
const AREAS: [Area; 3] = [Area::Nav, Area::PaneBar, Area::Sidebar];

/// The row: its title with the two buttons, then the "Undo" line while a reset can be undone, then
/// the hidden items.
pub(super) fn layout_row(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let panel = p.panel;
    let edit = Button::new("settings-layout-edit", t!("layout.edit").into_owned())
        .in_row()
        .key_stop()
        .track_focus(&panel.layout_edit_focus)
        .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(SettingsEvent::EditLayout)));
    let reset = Button::new(
        "settings-layout-reset",
        t!("settings.layout_reset").into_owned(),
    )
    .in_row()
    .key_stop()
    .disabled(layout::is_all_builtin(p.s))
    .track_focus(&panel.layout_reset_focus)
    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.reset_layout(window, cx)));
    let buttons = two_controls(edit, theme::s_8(), reset);

    let undo = panel.layout_undo.is_some().then(|| undo_line(panel, cx));
    let hidden: Vec<Item> = AREAS
        .iter()
        .flat_map(|area| layout::hidden_items(*area, p.s))
        .collect();
    let heading = (!hidden.is_empty()).then(|| {
        div()
            .pl(indent())
            .pr(theme::s_16())
            .pb(theme::s_8())
            .text_size(theme::fs_12())
            .text_color(theme::text_subtle())
            .child(SharedString::from(t!("layout.tray").into_owned()))
    });
    let shown = hidden.into_iter().enumerate().map(|(ix, item)| {
        let show = Button::new(
            ("settings-layout-show", ix),
            t!("settings.layout_show").into_owned(),
        )
        .selector(format!("settings-layout-show-{item:?}"))
        .in_row()
        .key_stop()
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            this.show_hidden_item(item, window, cx);
        }))
        .into_any_element();
        sub_row(item.name(), show)
    });
    div()
        .flex()
        .flex_col()
        .child(sub_row_with(t!("settings.layout"), None, buttons))
        .children(undo)
        .children(heading)
        .children(shown)
        .into_any_element()
}

/// Where a line under the row's title starts: lined up with the title.
fn indent() -> gpui::Pixels {
    title_inset()
}

/// "Layout reset" with its "Undo".
fn undo_line(panel: &SettingsPanel, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let text = SharedString::from(t!("settings.layout_reset_done").into_owned());
    div()
        .id("settings-layout-undo-note")
        // Read out as it appears.
        .a11y_live(gpui::Role::Status, text.clone())
        .pl(indent())
        .pr(theme::s_16())
        .pb(theme::s_12())
        .flex()
        .items_center()
        .gap(theme::s_8())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(theme::fs_12())
                .text_color(theme::text_subtle())
                .child(text),
        )
        .child(
            Button::new("settings-layout-undo", t!("settings.reset_undo").into_owned())
                .key_stop()
                .track_focus(&panel.layout_undo_focus)
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.undo_layout(window, cx);
                })),
        )
        .into_any_element()
}

impl SettingsPanel {
    /// "Reset layout": every area, the navigation group's place and the tab strip's go back to
    /// the built-in arrangement at once, and "Undo" takes the keyboard.
    fn reset_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut before = None;
        set(cx, |s| before = Some(layout::reset_all(s)));
        self.layout_undo = before;
        window.focus(&self.layout_undo_focus, cx);
        cx.notify();
    }

    /// "Undo" after "Reset layout": the arrangement goes back to what it was, and the keyboard to
    /// the button that reset it.
    fn undo_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(before) = self.layout_undo.take() else {
            return;
        };
        set(cx, |s| before.restore(s));
        window.focus(&self.layout_reset_focus, cx);
        cx.notify();
    }

    /// "Show" on a hidden item: it is drawn again; its row is gone from the list, so the keyboard
    /// goes to "Edit layout".
    fn show_hidden_item(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        set(cx, |s| layout::set_hidden(s, item, false));
        window.focus(&self.layout_edit_focus, cx);
        cx.notify();
    }
}
