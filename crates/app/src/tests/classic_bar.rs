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
    open_with_shell(cx, Arc::new(FakeShell::default()))
}

fn open_with_shell(
    cx: &mut TestAppContext,
    shell: Arc<FakeShell>,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    let fs = FakeFs::new();
    fs.insert_dir(HERE, vec![file("one.txt", 1), file("two.txt", 2)]);
    fs.insert_many(THERE, 3);
    let (ws, cx) = setup_workspace_with(cx, fs, shell, HERE);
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

#[cfg(windows)]
#[gpui::test]
fn classic_catalog_manages_groups_links_and_saved_filters(cx: &mut TestAppContext) {
    use crate::settings::catalog::Target;
    let (ws, cx) = open(cx);
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    let catalog = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| SettingsStore::global(cx).read(cx).settings.catalog.clone())
    };
    assert!(cx.debug_bounds("classic-catalog").is_none());
    cx.simulate_keystrokes("alt-q enter");
    click_drawn(cx, "catalog-folder-0");
    assert_eq!(
        catalog(cx).groups[0].items[0].target,
        Target::Folder(HERE.into())
    );
    click_drawn(cx, "catalog-create");
    cx.simulate_input("Project");
    cx.simulate_keystrokes("enter");
    assert_eq!(catalog(cx).groups[1].name, "Project");
    view.update(cx, |v, _| {
        v.selection.select_names([Arc::<str>::from("one.txt")])
    });
    click_drawn(cx, "catalog-files-1");
    assert_eq!(
        catalog(cx).groups[1].items[0].target,
        Target::File(Path::new(HERE).join("one.txt"))
    );
    cx.simulate_keystrokes("ctrl-j");
    cx.simulate_input("two");
    click_drawn(cx, "catalog-save-1");
    cx.simulate_input("My filter");
    cx.simulate_keystrokes("enter");
    assert_eq!(catalog(cx).groups[1].items[1].name, "My filter");
    click_drawn(cx, "catalog-edit-1-1");
    click_drawn(cx, "catalog-up");
    assert!(matches!(
        catalog(cx).groups[1].items[0].target,
        Target::Search(_)
    ));
    click_drawn(cx, "catalog-searches");
    assert!(cx.debug_bounds("catalog-open-1-1").is_none());
    cx.simulate_keystrokes("ctrl-j escape");
    click_drawn(cx, "catalog-open-1-0");
    view.update(cx, |v, _| assert_eq!(view_names(v), ["two.txt"]));
    click_drawn(cx, "catalog-all");
    click_drawn(cx, "catalog-edit-1-1");
    click_drawn(cx, "catalog-remove");
    assert_eq!(catalog(cx).groups[1].items.len(), 2);
    click_drawn(cx, "catalog-remove");
    assert_eq!(catalog(cx).groups[1].items.len(), 1);
    click_drawn(cx, "catalog-close");
    assert!(cx.debug_bounds("classic-catalog").is_none());
    change(cx, |s| s.select_layout_profile(LayoutProfile::Arke));
}

#[cfg(windows)]
#[gpui::test]
fn classic_quick_menu_runs_builtin_and_branch_actions(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    click_drawn(cx, "classic-tool-Drop(QuickAccess)");
    click_drawn(cx, "classic-command-Shortcut(Mini)");
    cx.update(|_, cx| {
        assert!(
            SettingsStore::global(cx)
                .read(cx)
                .settings
                .xy_style
                .flag("mini_tree", false)
        )
    });
    cx.simulate_keystrokes("alt-q down enter");
    click_drawn(cx, "catalog-preset-exe");
    view.update(cx, |v, _| assert_eq!(v.query, "ext:exe"));
    cx.simulate_keystrokes("alt-b");
    wait_until(cx, &view, "branch view", |v| {
        v.branch_view_active()
            && v.search
                .results
                .as_ref()
                .is_some_and(|r| !r.searching && r.hits.len() == 2)
    });
    cx.simulate_keystrokes("ctrl-j");
    cx.simulate_input("two");
    wait_until(cx, &view, "branch filter", |v| {
        v.branch_view_active()
            && v.search
                .results
                .as_ref()
                .is_some_and(|r| !r.searching && r.hits.len() == 1)
    });
    cx.simulate_keystrokes("escape");
    wait_until(cx, &view, "clear branch filter", |v| {
        v.branch_view_active()
            && v.search
                .results
                .as_ref()
                .is_some_and(|r| !r.searching && r.hits.len() == 2)
    });
    cx.simulate_keystrokes("alt-b");
    view.update(cx, |v, _| {
        assert!(!v.branch_view_active() && !v.search.mode)
    });
    change(cx, |s| s.select_layout_profile(LayoutProfile::Arke));
    assert!(cx.debug_bounds("classic-catalog").is_none());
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

#[gpui::test]
fn classic_task_manager_is_a_windows_tool_and_a_customizable_command(cx: &mut TestAppContext) {
    let (_ws, cx) = open(cx);
    let command = crate::commands::find("open_task_manager");
    assert_eq!(command.is_some(), cfg!(windows));
    let button = "classic-tool-open_task_manager";
    assert_eq!(cx.debug_bounds(button).is_some(), cfg!(windows));
    click_drawn(cx, "classic-tool-Drop(Tools)");
    assert_eq!(
        cx.debug_bounds(r#"classic-command-Command("open_task_manager")"#)
            .is_some(),
        cfg!(windows)
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    if let Some(command) = command {
        // Check the workspace listener without opening a native window in the test.
        assert!(command.default_keys().is_empty());
        assert!(cx.update(|window, cx| window.is_action_available(&*command.action(), cx)));
        change(cx, |s| s.pane_bar_hidden.push("task_manager".into()));
        assert!(cx.debug_bounds(button).is_none());
        click_drawn(cx, "classic-tool-edit_layout");
        // Layout handles use the preceding frame's control bounds.
        cx.update(|window, _| window.refresh());
        click_drawn(cx, "layout-piece-task_manager");
        click_drawn(cx, "layout-done");
        assert!(cx.debug_bounds(button).is_some());
    }
    change(cx, |s| s.select_layout_profile(LayoutProfile::Arke));
}

#[gpui::test]
fn control_panel_is_in_tools_and_optional_on_the_classic_toolbar(cx: &mut TestAppContext) {
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = open_with_shell(cx, Arc::clone(&shell));
    let button = "classic-tool-open_control_panel";
    let row = r#"classic-command-Command("open_control_panel")"#;
    assert!(cx.debug_bounds(button).is_none());
    click_drawn(cx, "classic-tool-Drop(Tools)");
    assert_eq!(cx.debug_bounds(row).is_some(), cfg!(windows));
    let command = crate::commands::find("open_control_panel");
    assert_eq!(command.is_some(), cfg!(windows));
    if let Some(command) = command {
        let task = cx
            .debug_bounds(r#"classic-command-Command("open_task_manager")"#)
            .unwrap();
        assert!(task.top() < cx.debug_bounds(row).unwrap().top());
        assert_eq!(command.label(), "Windows Control Panel");
        let views = |cx: &mut VisualTestContext| {
            ws.update(cx, |w, _| {
                w.tab_views().map(|v| v.entity_id()).collect::<Vec<_>>()
            })
        };
        let before = views(cx);
        let windows = cx.update(|_, cx| cx.windows().len());
        click_drawn(cx, row);
        wait_shell("Control Panel from menu", || {
            !shell.namespace_opened.lock().is_empty()
        });
        click_drawn(cx, "classic-tool-edit_layout");
        cx.update(|window, _| window.refresh());
        click_drawn(cx, "layout-piece-control_panel");
        click_drawn(cx, "layout-done");
        click_drawn(cx, button);
        wait_shell("Control Panel from toolbar", || {
            shell.namespace_opened.lock().len() >= 2
        });
        cx.simulate_keystrokes("ctrl-shift-p");
        cx.run_until_parked();
        cx.simulate_input("control panel");
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        wait_shell("Control Panel from palette", || {
            shell.namespace_opened.lock().len() >= 3
        });
        let panel = "shell:::{26EE0668-A00A-44D7-9371-BEB064C98683}";
        assert_eq!(*shell.namespace_opened.lock(), [panel; 3]);
        assert_eq!(views(cx), before);
        assert_eq!(cx.update(|_, cx| cx.windows().len()), windows);
    }
    change(cx, |s| s.select_layout_profile(LayoutProfile::Arke));
}

#[gpui::test]
fn classic_plugins_follow_tools_and_search_requires_a_live_provider(cx: &mut TestAppContext) {
    let (_ws, cx) = open(cx);
    screen::connect(cx);
    change(cx, |s| {
        s.search_everything = true;
        s.global_search = false;
    });
    let rows = |cx: &mut VisualTestContext| {
        screen::Screen::read(cx)
            .with_role("Menu")
            .flat_map(|menu| menu.descendants())
            .filter(|node| node.role() == "MenuItem")
            .map(|node| node.label().to_owned())
            .collect::<Vec<_>>()
    };
    cx.simulate_keystrokes("alt-f right right right right right");
    let tools = rows(cx);
    assert!(tools.contains(&t!("cmd.open_settings").into_owned()));
    assert!(!tools.contains(&t!("plugins.manager").into_owned()));
    cx.simulate_keystrokes("right");
    assert_eq!(
        rows(cx),
        [
            t!("plugins.manager"),
            t!("plugins.compare_selected"),
            t!("plugins.compare_folders"),
            t!("plugins.choose_compare"),
            t!("plugins.everything_search"),
            t!("plugins.refresh"),
            t!("plugins.add"),
        ]
        .map(std::borrow::Cow::into_owned)
    );
    // In a test window there is no native manager. Neither a disabled global index nor
    // an enabled index without an Everything provider should enter computer search.
    for enabled in [false, true] {
        if enabled {
            click_drawn(cx, "classic-tool-go_back");
            change(cx, |s| s.global_search = true);
            click_drawn(cx, "classic-tool-Drop(Plugins)");
        }
        cx.simulate_keystrokes("end up up enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("plugins-master").is_some());
        assert_eq!(settings(cx).global_search, enabled);
        assert!(settings(cx).search_everything);
    }
    change(cx, |s| s.select_layout_profile(LayoutProfile::Arke));
}

#[gpui::test]
fn classic_plugin_compare_uses_physical_order_and_respects_disabling(cx: &mut TestAppContext) {
    use crate::plugins::Problem;
    let (ws, cx) = open(cx);
    let left = ws.update(cx, |w, _| w.active_view().clone());
    let paths =
        |cx: &mut VisualTestContext, dirs| ws.update(cx, |w, cx| w.comparison_paths(dirs, cx));
    assert_eq!(paths(cx, false), Err(Problem::Same));
    click_drawn(cx, "classic-tool-plugin_compare");
    assert_eq!(
        left.update(cx, |e, _| e.notice.text.clone()),
        Some(Problem::Same.message().into_owned())
    );
    cx.dispatch_action(FocusOtherPane);
    cx.run_until_parked();
    let right = ws.update(cx, |w, _| w.active_view().clone());
    right.update(cx, |e, cx| e.navigate(THERE.into(), NavKind::New, cx));
    wait_until(cx, &right, "right", loaded(THERE));
    assert_eq!(
        paths(cx, false).unwrap(),
        [PathBuf::from(HERE), PathBuf::from(THERE)]
    );
    left.update(cx, |e, _| e.selection.select_name("one.txt".into()));
    assert_eq!(
        paths(cx, false).unwrap(),
        [
            PathBuf::from(HERE).join("one.txt"),
            PathBuf::from(THERE).join("one.txt")
        ]
    );
    left.update(cx, |e, _| {
        e.selection
            .select_names(["one.txt".into(), "two.txt".into()])
    });
    assert_eq!(paths(cx, false), Err(Problem::Selection));
    assert_eq!(
        paths(cx, true).unwrap(),
        [PathBuf::from(HERE), PathBuf::from(THERE)]
    );
    change(cx, |s| s.compare_enabled = false);
    cx.simulate_keystrokes("ctrl-alt-d");
    cx.run_until_parked();
    assert_eq!(
        right.update(cx, |e, _| e.notice.text.clone()),
        Some(Problem::Disabled.message().into_owned())
    );
    cx.dispatch_action(crate::workspace::OpenPlugins);
    cx.run_until_parked();
    assert_eq!(paths(cx, false), Err(Problem::Pair));
    change(cx, |s| s.select_layout_profile(LayoutProfile::Arke));
}

#[gpui::test]
fn plugin_compare_in_a_split_accepts_different_names(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(HERE, vec![file("a.txt", 1)]);
    fs.insert_dir(THERE, vec![file("b.txt", 2)]);
    let (ws, cx) = setup_workspace(cx, fs, HERE);
    let first = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &first, "left", loaded(HERE));
    assert_eq!(
        ws.update(cx, |w, cx| w.comparison_paths(false, cx)),
        Err(crate::plugins::Problem::Pair)
    );
    let (l, r) = super::tabs::split_to(&ws, cx, THERE);
    l.update(cx, |e, _| e.selection.select_name("a.txt".into()));
    r.update(cx, |e, _| e.selection.select_name("b.txt".into()));
    assert_eq!(
        ws.update(cx, |w, cx| w.comparison_paths(false, cx))
            .unwrap(),
        [
            PathBuf::from(HERE).join("a.txt"),
            PathBuf::from(THERE).join("b.txt")
        ]
    );
}

#[cfg(all(windows, feature = "standalone"))]
#[gpui::test]
fn plugin_management_is_explicit_and_falls_back_to_native(cx: &mut TestAppContext) {
    use crate::global_search::{GlobalSearch, Roots};
    let fs = FakeFs::new();
    fs.insert_dir(HERE, vec![file("a.txt", 1)]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, Arc::clone(&fs), Arc::clone(&shell), HERE);
    let view = ws.update(cx, |w, _| w.active_view().clone());
    wait_until(cx, &view, "left", loaded(HERE));
    cx.simulate_resize(size(px(1440.), px(1100.)));
    cx.update(|_, cx| {
        GlobalSearch::init(fs, shell.clone(), Roots::Fixed(vec![HERE.into()]), None, cx)
    });
    change(cx, |s| {
        s.global_search = true;
        s.search_everything = true;
    });
    cx.dispatch_action(crate::workspace::OpenPlugins);
    cx.run_until_parked();
    click_drawn(cx, "plugins-master");
    assert!(!settings(cx).plugins_enabled);
    click_drawn(cx, "plugins-index");
    assert!(settings(cx).search_everything);
    wait_until_app(cx, &view, "fallback index", |_, cx| {
        GlobalSearch::local_service(cx)
            .is_some_and(|s| s.status().count.is_some() && s.status().scanning.is_none())
    });
    let index = cx.update(|_, cx| {
        assert_eq!(
            GlobalSearch::global(cx).unwrap().read(cx).provider_name(),
            None
        );
        GlobalSearch::local_index(cx).unwrap()
    });
    let hits = index
        .search(
            "a.txt",
            Default::default(),
            arke_core::index_query::NameMatch::Exact,
            10,
            false,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, PathBuf::from(HERE).join("a.txt"));
    drop(index);
    click_drawn(cx, "plugins-master");
    click_drawn(cx, "plugins-index");
    assert!(!settings(cx).search_everything);
    click_drawn(cx, "plugins-compare");
    assert!(!settings(cx).compare_enabled);
    click_drawn(cx, "plugins-compare");
    let exe = std::env::current_exe().unwrap();
    shell
        .local_disks
        .lock()
        .push(exe.parent().unwrap().to_owned());
    shell.picks.lock().extend([
        Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/plugins/example.json")),
        Some(exe.clone()),
    ]);
    click_drawn(cx, "plugins-provider");
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    assert_eq!(settings(cx).plugins.selected, crate::plugins::BEYOND);
    click_drawn(cx, "plugin-install");
    wait_until_app(cx, &view, "manifest", |_, cx| {
        SettingsStore::try_global(cx)
            .unwrap()
            .read(cx)
            .settings
            .plugins
            .custom()
            .is_some()
    });
    assert!(settings(cx).plugins.bindings.is_empty());
    click_drawn(cx, "plugin-browse");
    wait_until_app(cx, &view, "binding", |_, cx| {
        SettingsStore::try_global(cx)
            .unwrap()
            .read(cx)
            .settings
            .plugins
            .bindings
            .get("org.example.compare")
            == Some(&exe)
    });
    click_drawn(cx, "plugin-clear");
    assert!(settings(cx).plugins.bindings.is_empty());
    click_drawn(cx, "plugin-remove");
    assert_eq!(*settings(cx).plugins, crate::plugins::Catalog::default());
    assert!(exe.is_file());
}
