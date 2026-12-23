//! Two independent tab strips over the same live tabs. A tab never moves out of `Workspace::tabs`:
//! subscriptions, pinned tabs, file drops and the session still have one stable identity per tab.

use std::cell::Cell;
use std::path::PathBuf;

use arke_core::NavKind;
use gpui::{
    AnyElement, App, ClickEvent, Context, KeyDownEvent, Pixels, ScrollHandle, Window, div,
    prelude::*,
};
use rust_i18n::t;

use super::{OpenPalette, Workspace, tabstrip};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::settings::SessionTab;
use crate::theme;

const DECK: &str = "classic_deck";

/// Imported tabs keep their side, not the other window's selection, split or divider.
pub(super) fn append_window_tabs(front: &mut crate::settings::Session, tabs: Vec<SessionTab>) {
    let layout = front
        .tabs
        .iter()
        .find_map(|t| t.other.get(DECK)?.as_u64())
        .map(|marker| marker & !3);
    for mut tab in tabs {
        if let Some(layout) = layout {
            let side = tab.other.get(DECK).and_then(|v| v.as_u64()).unwrap_or(0) & 1;
            tab.other.insert(DECK.to_owned(), (layout | side).into());
        } else {
            tab.other.remove(DECK);
        }
        front.tabs.push(tab);
    }
}

pub(super) struct Decks {
    enabled: Option<bool>,
    show_strips: bool,
    selected: [Option<u64>; 2],
    pub(super) ratio: f32,
    pub(super) scroll: [ScrollHandle; 2],
    revealed: [Cell<Option<(u64, usize, Pixels)>>; 2],
}

impl Default for Decks {
    fn default() -> Self {
        Self {
            enabled: None,
            show_strips: false,
            selected: [None; 2],
            ratio: 0.5,
            scroll: Default::default(),
            revealed: Default::default(),
        }
    }
}

impl Workspace {
    pub(super) fn classic_window(&self, cx: &App) -> bool {
        theme::classic() && !self.page_shown() && !Self::tabs_in_title(cx)
    }

    pub(super) fn classic_page(&self, cx: &App) -> bool {
        theme::classic()
            && !Self::tabs_in_title(cx)
            && (self.settings_open() || self.welcome_open())
    }

    pub(super) fn classic_can_split(&self, cx: &App) -> bool {
        self.edit.is_none()
            && self.classic_window(cx)
            && Self::strip_own_row(cx)
            && !self.tabs[self.active].is_split()
    }

    fn deck_folder(&self, right: bool) -> Option<usize> {
        let selected = self.decks.selected[usize::from(right)];
        self.tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| {
                tab.classic_right == right
                    && !tab.is_split()
                    && self.page_title(tab.view().entity_id()).is_none()
            })
            .min_by_key(|(_, tab)| Some(tab.id) != selected)
            .map(|(ix, _)| ix)
    }

    pub(super) fn classic_pair(&self) -> Option<[usize; 2]> {
        if !theme::classic() || self.decks.enabled != Some(true) || self.page_shown() {
            return None;
        }
        let tab = self.tabs.get(self.active)?;
        if tab.is_split() || !self.decks.show_strips {
            return None;
        }
        let peer = self.deck_folder(!tab.classic_right)?;
        Some(if tab.classic_right {
            [peer, self.active]
        } else {
            [self.active, peer]
        })
    }

    pub(super) fn classic_dual(&self) -> bool {
        self.classic_pair().is_some()
    }

    pub(super) fn classic_peer(&self, ix: usize) -> Option<usize> {
        let [left, right] = self.classic_pair()?;
        if ix == left {
            Some(right)
        } else if ix == right {
            Some(left)
        } else {
            None
        }
    }

    pub(super) fn prepare_decks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.decks.show_strips = Self::strip_own_row(cx);
        if !self.classic_can_split(cx) {
            return;
        }
        let tab = &self.tabs[self.active];
        self.decks.selected[usize::from(tab.classic_right)] = Some(tab.id);
        if self.decks.enabled.is_none() && tab.view().read(cx).display_path().is_some() {
            self.decks.enabled = Some(true);
            if self.classic_pair().is_none() {
                // Creating Explorer focuses its list, so it must run outside paint.
                cx.defer_in(window, |this, window, cx| {
                    if this.classic_can_split(cx)
                        && this.decks.enabled == Some(true)
                        && !this.classic_dual()
                    {
                        this.open_classic_peer(this.current_dir(cx), true, false, window, cx);
                    }
                });
            }
        }
        if let Some([left, right]) = self.classic_pair() {
            self.decks.selected = [Some(self.tabs[left].id), Some(self.tabs[right].id)];
        }
    }

    pub(super) fn toggle_decks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.release_tab_widths();
        if self.classic_dual() {
            self.decks.enabled = Some(false);
        } else {
            self.decks.enabled = Some(true);
            if !self.classic_dual() {
                self.open_classic_peer(self.current_dir(cx), true, false, window, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn open_classic_peer(
        &mut self,
        path: PathBuf,
        new: bool,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let right = !self.tabs[self.active].classic_right;
        self.decks.enabled = Some(true);
        let ix = if !new
            && let Some(ix) = self.deck_folder(right)
            && !self.tabs[ix].pinned
        {
            self.tabs[ix]
                .view()
                .update(cx, |e, cx| e.navigate(path, NavKind::New, cx));
            ix
        } else {
            let ix = self.insert_tab(path, self.tabs.len(), false, window, cx);
            self.tabs[ix].classic_right = right;
            ix
        };
        self.decks.selected[usize::from(right)] = Some(self.tabs[ix].id);
        if focus {
            self.activate(ix, window, cx);
        }
        cx.notify();
    }

    pub(super) fn deck_indices(&self, ix: usize) -> Vec<usize> {
        let Some(tab) = self.tabs.get(ix) else {
            return Vec::new();
        };
        let right = tab.classic_right;
        let dual = self.classic_dual();
        self.tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| !dual || tab.classic_right == right)
            .map(|(i, _)| i)
            .collect()
    }

    pub(super) fn cycle_deck(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tabs = self.deck_indices(self.active);
        let at = tabs.iter().position(|&ix| ix == self.active).unwrap_or(0);
        let delta = if forward { 1 } else { tabs.len() - 1 };
        self.activate(tabs[(at + delta) % tabs.len()], window, cx);
    }

    pub(super) fn classic_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.edit.is_some()
            || !(self.classic_window(cx) || self.classic_page(cx))
            || self.palette.open.is_some()
            || self.menu.is_some()
        {
            return false;
        }
        let ks = &event.keystroke;
        let m = ks.modifiers;
        if m.platform || m.shift {
            return false;
        }
        match (ks.key.as_str(), m.control, m.alt) {
            ("f10", false, false) if self.classic_can_split(cx) => self.toggle_decks(window, cx),
            ("j", true, false) if !self.page_shown() => self.focus_classic_filter(window, cx),
            ("q", false, true) if !self.page_shown() => self.quick_access_menu(window, cx),
            ("b", false, true) if !self.page_shown() => {
                self.run_quick(super::catalog::Quick::Branch, window, cx)
            }
            ("f", false, true)
                if crate::settings::SettingsStore::global(cx)
                    .read(cx)
                    .settings
                    .classic_menu =>
            {
                self.focus_classic_menu(window, cx)
            }
            _ => return false,
        }
        cx.stop_propagation();
        true
    }

    /// Both the single strip and a split deck use the same live row, including its pin, close,
    /// drag, drop and menu handlers. `shown` can be the current tab in the unfocused deck.
    pub(super) fn classic_tab(
        &self,
        ix: usize,
        shown: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tab = &self.tabs[ix];
        let right = if tab.is_split() {
            tab.active_pane == 1
        } else {
            tab.classic_right
        };
        let accent =
            (ix == shown).then(|| crate::prefs::classic_pane_color(ix == self.active, right));
        self.sidebar.update(cx, |sidebar, cx| {
            sidebar.tab_row(
                ix,
                true,
                Some(tabstrip::ClassicTab {
                    accent,
                    right,
                    focused: ix == self.active,
                }),
                cx,
            )
        })
    }

    pub(super) fn classic_strip(&self, shown: usize, cx: &mut Context<Self>) -> AnyElement {
        let tab = &self.tabs[shown];
        let side = usize::from(tab.classic_right);
        let scroll = &self.decks.scroll[side];
        let indices = self.deck_indices(shown);
        let at = indices.iter().position(|&ix| ix == shown).unwrap_or(0);
        let reveal = (tab.id, at, scroll.bounds().size.width);
        if self.decks.revealed[side].get() != Some(reveal) {
            if scroll.bounds_for_item(at).is_some() {
                self.decks.revealed[side].set(Some(reveal));
                scroll.scroll_to_item(at);
            } else {
                // A newly appended tab first gets bounds in this frame's layout.
                cx.notify();
            }
        }
        let width = self
            .held_tab_width(Some(side))
            .unwrap_or_else(|| theme::scaled_px(128.));
        let tabs = indices
            .into_iter()
            .map(|ix| {
                div()
                    .flex_shrink(1.)
                    .w(width)
                    .min_w(theme::scaled_px(tabstrip::CLASSIC_TAB_MIN_W))
                    .child(self.classic_tab(ix, shown, cx))
            })
            .collect::<Vec<_>>();
        let new_tab = div()
            .id(("classic-new", side))
            .debug_selector(move || format!("classic-new-{side}"))
            .a11y_button(t!("sidebar.new_tab"))
            .cursor_pointer()
            .size(theme::h_ctl())
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::r_8())
            .hover(|d| d.bg(theme::wash_strong()))
            .child(
                gpui::svg()
                    .path(Icon::Plus.path())
                    .size(theme::icon())
                    .text_color(theme::text_muted()),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.activate(shown, window, cx);
                this.open_palette(&OpenPalette, window, cx);
            }));
        div()
            .id(("classic-strip", side))
            .debug_selector(move || {
                if side == 0 {
                    "tab-strip".to_owned()
                } else {
                    "tab-strip-right".to_owned()
                }
            })
            .a11y(
                gpui::Role::TabList,
                format!("{} {}", t!("sidebar.tabs"), side + 1),
            )
            .relative()
            .flex()
            .items_center()
            .flex_none()
            .w_full()
            .pl(theme::s_4())
            .gap(theme::s_4())
            .h(theme::h_bar().max(theme::fs_controls(theme::fs_13()) * 1.45))
            .font_family(theme::controls_font())
            .text_size(theme::fs_controls(theme::fs_13()))
            .bg(theme::list_paper(false))
            .children(self.strip_leave_watch(Some(side), cx))
            .children(crate::explorer::edge_scroller(
                scroll.clone(),
                crate::explorer::ScrollAxis::Horizontal,
                cx,
            ))
            .child(
                div()
                    .id(("classic-tabs", side))
                    .flex()
                    .items_center()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .track_scroll(scroll)
                    .children(tabs),
            )
            .child(new_tab)
            .into_any_element()
    }

    // Use the session's extension map so stock Arke preserves the grouping on a round trip.
    pub(super) fn deck_marker(&self, ix: usize) -> Option<u32> {
        let tab = &self.tabs[ix];
        let enabled = self.decks.enabled?;
        let selected = self.decks.selected[usize::from(tab.classic_right)] == Some(tab.id);
        Some(
            u32::from(tab.classic_right)
                | (u32::from(selected) << 1)
                | (u32::from(enabled) << 2)
                | ((self.decks.ratio * 1000.).round() as u32) << 3,
        )
    }

    pub(super) fn deck_matches(&self, ix: usize, saved: &SessionTab) -> bool {
        self.deck_marker(ix).map(u64::from)
            == saved.other.get(DECK).and_then(serde_json::Value::as_u64)
    }

    pub(super) fn save_deck(&self, ix: usize) -> serde_json::Map<String, serde_json::Value> {
        let mut other = serde_json::Map::new();
        if let Some(marker) = self.deck_marker(ix) {
            other.insert(DECK.to_owned(), marker.into());
        }
        other
    }

    pub(super) fn restore_deck(&mut self, ix: usize, saved: &SessionTab) {
        let Some(marker) = saved.other.get(DECK).and_then(serde_json::Value::as_u64) else {
            return;
        };
        let side = usize::from(marker & 1 != 0);
        self.tabs[ix].classic_right = side == 1;
        if marker & 2 != 0 {
            self.decks.selected[side] = Some(self.tabs[ix].id);
        }
        self.decks.enabled = Some(marker & 4 != 0);
        self.decks.ratio = ((marker >> 3) as f32 / 1000.).clamp(0.2, 0.8);
    }
}
