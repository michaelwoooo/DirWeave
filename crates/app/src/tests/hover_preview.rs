//! Hovering a file previews it without activating the row or borrowing Quick Look's state.

use super::*;
use crate::settings::{LayoutProfile, SettingsStore};
use gpui::{Modifiers, MouseButton, ScrollDelta, ScrollEvent, point, px};

const ROOT: &str = r"C:\hover";
const CARD: &str = "classic-hover-preview";

fn folder(cx: &mut TestAppContext) -> (Arc<FakeFs>, Entity<Explorer>, &mut VisualTestContext) {
    let fs = FakeFs::new();
    let mut entries = vec![
        file("a.txt", 6),
        file("b.toml", 12000),
        Entry::new("c.txt", EntryKind::File, 25, None, 0x40_0000),
        Entry::new("d.txt", EntryKind::File, 25, None, 0x400),
        file("e.pdf", 100 << 20),
    ];
    entries.extend((0..100).map(|n| file(&format!("z{n}.bin"), 1)));
    fs.insert_dir(ROOT, entries);
    fs.set_content(Path::new(ROOT).join("a.txt"), b"chosen".to_vec());
    fs.set_content(
        Path::new(ROOT).join("b.toml"),
        b"[section]\r\nexample = true\r\n".repeat(400),
    );
    let (view, cx) = setup(cx, Arc::clone(&fs), Arc::default(), ROOT);
    wait_until(cx, &view, "folder", loaded(ROOT));
    cx.simulate_resize(gpui::size(px(1200.), px(800.)));
    cx.update(|window, cx| {
        window.activate_window();
        SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|s| s.select_layout_profile(LayoutProfile::Classic), cx)
        });
        crate::theme::set_classic(true);
        crate::prefs::apply(&SettingsStore::global(cx).read(cx).settings.clone(), cx);
        window.refresh();
    });
    cx.run_until_parked();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |v, cx| v.media_is_local(Path::new(ROOT), cx)) {
        cx.run_until_parked();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    (fs, view, cx)
}

fn tick(cx: &mut VisualTestContext, ms: u64) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
}

fn wait_card(cx: &mut VisualTestContext) {
    tick(cx, 520);
    let deadline = Instant::now() + Duration::from_secs(4);
    while cx.debug_bounds(CARD).is_none() {
        assert!(Instant::now() < deadline, "hover preview did not appear");
        std::thread::sleep(Duration::from_millis(5));
        cx.run_until_parked();
    }
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "Windows local volume")]
fn classic_hover_scroll_and_escape_leave_selection_and_list_alone(cx: &mut TestAppContext) {
    let (fs, view, cx) = folder(cx);
    let at = cx.debug_bounds("hover-name-1").unwrap().center();
    let path = Path::new(ROOT).join("b.toml");
    assert_eq!(view.update(cx, |v, _| selected_names(v)), ["a.txt"]);
    let before = view.update(cx, |v, _| v.list_scroll_for_test());
    cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::none());
    tick(cx, 450);
    assert!(cx.debug_bounds(CARD).is_none() && !fs.read_paths().contains(&path));
    wait_card(cx);
    assert!(!cx.debug_bounds(CARD).unwrap().contains(&at));
    assert!(fs.read_paths().contains(&path));
    let top = cx.debug_bounds("hover-document").unwrap().top();
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0., -4.)),
        ..Default::default()
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("hover-document").unwrap().top() < top);
    assert_eq!(view.update(cx, |v, _| v.list_scroll_for_test()), before);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds(CARD).is_none());
    assert_eq!(view.update(cx, |v, _| selected_names(v)), ["a.txt"]);
    cx.simulate_keystrokes("space");
    assert!(view.update(cx, |v, _| v.quick_look.open && v.cursor == Some(0)));
    crate::theme::set_classic(false);
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "Windows local volume")]
fn classic_hover_skips_placeholders_and_cancels_when_leaving_or_disabled(cx: &mut TestAppContext) {
    let (fs, _view, cx) = folder(cx);
    for zone in ["hover-name-2", "hover-name-3", "hover-name-4"] {
        assert!(cx.debug_bounds(zone).is_none());
    }
    let at = cx.debug_bounds("hover-name-1").unwrap().center();
    let outside = point(px(950.), at.y);
    cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::none());
    tick(cx, 200);
    cx.simulate_mouse_move(outside, None::<MouseButton>, Modifiers::none());
    tick(cx, 600);
    assert!(!fs.read_paths().contains(&Path::new(ROOT).join("b.toml")));
    cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::none());
    wait_card(cx);
    cx.simulate_mouse_move(outside, None::<MouseButton>, Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds(CARD).is_none());
    cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::none());
    wait_card(cx);
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |s, cx| s.update(|s| s.classic_hover = false, cx))
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds(CARD).is_none());
    assert!(cx.debug_bounds("hover-name-1").is_none());
    crate::theme::set_classic(false);
}
