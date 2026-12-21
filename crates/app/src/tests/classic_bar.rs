//! The Classic controls are global, but every folder command is for just the visible active side.

use gpui::{px, size};

use super::*;
use crate::explorer::{FocusOtherPane, ViewMode};
use crate::settings::{LayoutProfile, Settings, SettingsStore};

const HERE: &str = r"C:\work";
const THERE: &str = r"C:\other";

fn change(cx: &mut VisualTestContext, edit: impl FnOnce(&mut Settings) + 'static) {
    cx.update(|_, cx| SettingsStore::global(cx).update(cx, |s, cx| s.update(edit, cx)));
    cx.run_until_parked();
}

fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let fs = FakeFs::new();
    fs.insert_dir(HERE, vec![file("one.txt", 1), file("two.txt", 2)]);
    fs.insert_many(THERE, 3);
    let (ws, cx) = setup_workspace(cx, fs, HERE);
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "first folder", loaded(HERE));
    cx.simulate_resize(size(px(1440.), px(800.)));
    assert!(cx.debug_bounds("classic-bar").is_none());
    change(cx, |s| s.select_layout_profile(LayoutProfile::Classic));
    for side in ws.update(cx, |w, _| w.tab_views().cloned().collect::<Vec<_>>()) {
        wait_until(cx, &side, "visible folder", loaded(HERE));
    }
    (ws, cx)
}

#[gpui::test]
fn classic_settings_and_welcome_share_the_chrome_without_folder_actions(cx: &mut TestAppContext) {
    let (_ws, cx) = open(cx);
    let check_page = |cx: &mut VisualTestContext, body: &'static str| {
        cx.run_until_parked();
        let mut bottom = px(0.);
        for name in [
            "classic-caption",
            "classic-menu",
            "classic-toolbar",
            "tab-strip",
            "classic-page-path",
            body,
        ] {
            let bounds = cx
                .debug_bounds(name)
                .unwrap_or_else(|| panic!("missing {name}"));
            assert!(
                bounds.top() + px(0.01) >= bottom,
                "{name} overlaps: {bounds:?} vs {bottom:?}"
            );
            bottom = bounds.bottom();
        }
        assert!(cx.debug_bounds("classic-page-status").is_some());
        for hidden in ["classic-tool-delete", "classic-address", "classic-filter"] {
            assert!(
                cx.debug_bounds(hidden).is_none(),
                "hidden folder command: {hidden}"
            );
        }
    };
    click_drawn(cx, "classic-tool-open_settings");
    check_page(cx, "classic-settings-toolbar");
    assert!(cx.debug_bounds("settings-search").is_some());
    click_drawn(cx, "classic-tool-go_back");
    assert!(cx.debug_bounds("tab-strip-right").is_some());
    cx.dispatch_action(crate::workspace::OpenSetupGuide);
    check_page(cx, "classic-welcome-heading");
    click_drawn(cx, "classic-tool-go_back");
    assert!(cx.debug_bounds("classic-address").is_some());
    assert!(cx.debug_bounds("tab-strip-right").is_some());
    change(cx, |s| s.select_layout_profile(LayoutProfile::Arke));
}

#[gpui::test]
fn classic_active_color_depends_on_the_visible_side(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    let sides = ws.update(cx, |w, _| w.tab_views().cloned().collect::<Vec<_>>());
    let colors = |cx: &mut VisualTestContext| {
        [0, 1].map(|i| {
            sides[i].update(cx, |e, _| {
                (e.pane.right, e.pane.active, e.path_field_for_test().0)
            })
        })
    };
    let expected = |right, active| {
        (
            right,
            active,
            gpui::Rgba::from(crate::prefs::classic_pane_color(active, right)),
        )
    };
    assert_eq!(colors(cx), [expected(false, true), expected(true, false)]);
    assert_ne!(expected(false, true).2, expected(true, true).2);
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(colors(cx), [expected(false, false), expected(true, true)]);
    change(cx, |s| s.select_layout_profile(LayoutProfile::Arke));
}

#[gpui::test]
fn classic_tabs_raise_each_current_sheet_and_keep_background_close_targets(
    cx: &mut TestAppContext,
) {
    let (ws, cx) = open(cx);
    screen::connect(cx);
    let selected = |cx: &mut VisualTestContext| {
        screen::Screen::read(cx)
            .with_role("Tab")
            .filter(|tab| tab.selected() == Some(true))
            .count()
    };
    let active = |cx: &mut VisualTestContext| ws.update(cx, |w, _| w.active_view().entity_id());
    let check_tabs = |cx: &mut VisualTestContext| {
        let back = cx.debug_bounds("classic-sheet-0").unwrap();
        let front = cx.debug_bounds("classic-sheet-2").unwrap();
        assert!(front.top() < back.top());
        assert_eq!(front.bottom(), back.bottom());
        assert_eq!(
            front.bottom(),
            cx.debug_bounds("tab-strip").unwrap().bottom()
        );
        let close = cx.debug_bounds("tab-close-0").expect("background close");
        assert!(back.contains(&close.center()));
        assert!(cx.debug_bounds("tab-title-0").unwrap().right() <= close.left());
    };

    click_drawn(cx, "classic-new-0");
    let left = active(cx);
    assert_eq!(selected(cx), 2, "each strip has a current tab");
    check_tabs(cx);
    assert_eq!(
        cx.debug_bounds("classic-sheet-1").unwrap().top(),
        cx.debug_bounds("classic-sheet-2").unwrap().top()
    );
    click_drawn(cx, "tab-close-0");
    assert_eq!(
        active(cx),
        left,
        "closing a background tab does not activate it"
    );
    assert_eq!(ws.update(cx, |w, _| w.tab_views().count()), 2);

    cx.simulate_keystrokes("f10");
    cx.run_until_parked();
    click_drawn(cx, "strip-new-tab");
    assert_eq!(selected(cx), 1);
    check_tabs(cx);
    let current = active(cx);
    click_drawn(cx, "tab-close-0");
    assert_eq!(active(cx), current);
    assert_eq!(ws.update(cx, |w, _| w.tab_views().count()), 2);
    change(cx, |s| s.select_layout_profile(LayoutProfile::Arke));
    assert!(cx.debug_bounds("classic-sheet-0").is_none());
}

#[gpui::test]
fn classic_white_sheet_follows_the_active_pane(cx: &mut TestAppContext) {
    use crate::settings::ThemeMode;
    let (ws, cx) = open(cx);
    change(cx, |s| s.theme = ThemeMode::Light);
    let sides = ws.update(cx, |w, _| w.tab_views().cloned().collect::<Vec<_>>());
    let paper =
        |cx: &mut VisualTestContext| [0, 1].map(|i| sides[i].update(cx, |e, _| e.pane_paper()));
    let (white, gray) = (gpui::rgb(0xffffff), gpui::rgb(0xf6f6f6));
    assert_eq!(paper(cx), [white, gray]);
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(paper(cx), [gray, white]);
    change(cx, |s| s.theme = ThemeMode::Dark);
    assert_eq!(paper(cx), [crate::theme::paper(); 2]);
    change(cx, |s| s.select_layout_profile(LayoutProfile::Arke));
}

#[gpui::test]
fn classic_search_expands_below_the_address_only_on_request(cx: &mut TestAppContext) {
    use crate::explorer::scope::Scope;
    let (ws, cx) = open(cx);
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    let check_closed = |cx: &mut VisualTestContext| {
        assert!(cx.debug_bounds("classic-caption").is_some());
        assert!(cx.debug_bounds("filter-box").is_none());
        assert!(cx.debug_bounds("classic-search").is_none());
        assert!(cx.debug_bounds("classic-filter").is_some());
    };
    check_closed(cx);
    cx.simulate_keystrokes("ctrl-j");
    cx.simulate_input("one");
    cx.run_until_parked();
    check_closed(cx);
    cx.simulate_keystrokes("escape ctrl-f");
    cx.run_until_parked();
    let search = cx.debug_bounds("classic-search").expect("find bar");
    assert!(search.top() >= cx.debug_bounds("classic-address").unwrap().bottom());
    assert_eq!(view.update(cx, |v, _| v.scope()), Scope::Subfolders);
    cx.simulate_input("two");
    cx.run_until_parked();
    assert_eq!(view.update(cx, |v, _| v.query.clone()), "two");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    check_closed(cx);
    assert!(view.update(cx, |v, _| v.query.is_empty() && !v.search.mode));
    click_drawn(cx, "classic-tool-focus_search");
    assert!(cx.debug_bounds("classic-search").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    check_closed(cx);
    change(cx, |s| s.select_layout_profile(LayoutProfile::Arke));
    assert!(cx.debug_bounds("classic-caption").is_none());
    assert!(cx.debug_bounds("filter-box").is_some());
}

#[gpui::test]
fn classic_address_click_selects_the_active_path_once(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    let copy = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("ctrl-c");
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
    };
    let bar = cx.debug_bounds("classic-address").unwrap();
    let text = gpui::point(bar.left() + px(42.), bar.center().y);
    cx.simulate_click(text, gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(copy(cx).as_deref(), Some(HERE));
    click_drawn(cx, "classic-address");
    cx.simulate_input("x");
    cx.simulate_keystrokes("ctrl-a");
    assert_eq!(copy(cx).as_deref(), Some(r"C:\workx"));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    click_drawn(cx, "classic-address");
    cx.simulate_input(THERE);
    cx.simulate_keystrokes("enter");
    let left = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &left, "changed left address", loaded(THERE));
    click_drawn(cx, "classic-address");
    assert_eq!(copy(cx).as_deref(), Some(THERE));
    cx.simulate_keystrokes("escape");
    cx.dispatch_action(FocusOtherPane);
    cx.run_until_parked();
    click_drawn(cx, "classic-address");
    assert_eq!(copy(cx).as_deref(), Some(HERE));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    let button = gpui::MouseButton::Left;
    let plain = gpui::Modifiers::none();
    cx.simulate_mouse_down(text, button, plain);
    cx.run_until_parked();
    cx.simulate_mouse_move(bar.center(), button, plain);
    cx.simulate_mouse_up(bar.center(), button, plain);
    cx.run_until_parked();
    let part = copy(cx).expect("dragged part of the path");
    assert!(!part.is_empty() && part != HERE && HERE.ends_with(&part));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    change(cx, |s| s.select_layout_profile(LayoutProfile::Arke));
}

#[gpui::test]
fn live_filter_toolbar_and_address_follow_the_active_side(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    let first = ws.update(cx, |ws, _| ws.active_view().clone());
    cx.simulate_keystrokes("ctrl-j");
    cx.simulate_input("one");
    cx.run_until_parked();
    assert_eq!(first.update(cx, |e, _| e.query.clone()), "one");
    assert_eq!(
        first.update(cx, |e, _| e.view().map(|entries| entries.len())),
        Some(1)
    );
    // Pressing this with the filter focused must still change the active folder's view.
    click_drawn(cx, "classic-tool-view_icons");
    assert_eq!(first.update(cx, |e, _| e.view_mode), ViewMode::Icons);
    cx.dispatch_action(FocusOtherPane);
    cx.run_until_parked();
    let second = ws.update(cx, |ws, _| ws.active_view().clone());
    assert_ne!(first.entity_id(), second.entity_id());
    assert!(second.update(cx, |e, _| e.query.is_empty()));
    cx.simulate_keystrokes("ctrl-l");
    cx.simulate_input(THERE);
    cx.simulate_keystrokes("enter");
    wait_until(cx, &second, "address navigation", loaded(THERE));
    assert_eq!(first.update(cx, |e, _| e.query.clone()), "one");
    cx.dispatch_action(FocusOtherPane);
    cx.simulate_keystrokes("ctrl-j escape");
    cx.run_until_parked();
    assert!(first.update(cx, |e, _| e.query.is_empty()));
    change(cx, |s| s.select_layout_profile(LayoutProfile::Arke));
}

#[gpui::test]
fn keyboard_menu_runs_a_list_command_and_rows_follow_layout_settings(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    cx.simulate_keystrokes("ctrl-l alt-f");
    cx.run_until_parked();
    assert!(cx.debug_bounds("classic-popup").is_some());
    // File > right to Edit > penultimate row (Select all).
    cx.simulate_keystrokes("right end up enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("classic-popup").is_none());
    assert_eq!(view.update(cx, |e, _| e.selection.len()), 2);
    change(cx, |s| {
        s.classic_menu = false;
        s.pane_bar_hidden = vec!["cut".to_owned()];
        s.pane_bar_order = vec!["copy".to_owned(), "new_folder".to_owned()];
    });
    assert!(cx.debug_bounds("classic-menu").is_none());
    assert!(cx.debug_bounds("classic-tool-cut").is_none());
    let copy = cx.debug_bounds("classic-tool-copy").expect("Copy drawn");
    let new = cx
        .debug_bounds("classic-tool-new_folder")
        .expect("New folder drawn");
    assert!(copy.left() < new.left());
    change(cx, |s| s.classic_toolbar = false);
    assert!(cx.debug_bounds("classic-toolbar").is_none());
    assert!(cx.debug_bounds("classic-address").is_some());
    assert!(cx.debug_bounds("classic-filter").is_some());
    change(cx, |s| s.select_layout_profile(LayoutProfile::Arke));
    assert!(cx.debug_bounds("classic-bar").is_none());
}
