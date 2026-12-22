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
        file("f.svg", 120),
        file("g.pdf", 512),
    ];
    entries.extend((0..100).map(|n| file(&format!("z{n}.bin"), 1)));
    fs.insert_dir(ROOT, entries);
    fs.set_content(Path::new(ROOT).join("a.txt"), b"chosen".to_vec());
    fs.set_content(
        Path::new(ROOT).join("f.svg"),
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="red"/></svg>"#.to_vec(),
    );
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

fn options(cx: &mut VisualTestContext, values: &[(&str, &str)]) {
    cx.update(|window, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |s| {
                    let style = Arc::make_mut(&mut s.xy_style);
                    style.values = values.iter().map(|&(k, v)| (k.into(), v.into())).collect();
                },
                cx,
            );
        });
        crate::prefs::apply(&SettingsStore::global(cx).read(cx).settings.clone(), cx);
        window.refresh();
    });
    cx.run_until_parked();
}

fn wait_card(cx: &mut VisualTestContext) {
    tick(cx, 520);
    wait_overlay(cx, CARD);
}

fn wait_overlay(cx: &mut VisualTestContext, id: &'static str) {
    let deadline = Instant::now() + Duration::from_secs(4);
    while cx.debug_bounds(id).is_none() {
        assert!(Instant::now() < deadline, "{id} did not appear");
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

#[gpui::test]
#[cfg_attr(not(windows), ignore = "Windows local volume")]
fn classic_hover_uses_its_own_formats_delay_and_path_exclusions(cx: &mut TestAppContext) {
    let (fs, _view, cx) = folder(cx);
    let path = Path::new(ROOT).join("b.toml");
    options(
        cx,
        &[
            ("hover_blacklist", r"*.bak; C:/Ho?er/*.TOML"),
            ("hover_delay_ms", "0"),
        ],
    );
    let at = cx.debug_bounds("hover-name-1").unwrap().center();
    cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::none());
    tick(cx, 600);
    assert!(cx.debug_bounds(CARD).is_none() && !fs.read_paths().contains(&path));
    options(
        cx,
        &[
            ("hover_delay_ms", "850"),
            ("preview_text", "0"),
            ("hover_images", "0"),
            ("hover_pdf", "0"),
        ],
    );
    for zone in ["hover-name-5", "hover-name-6"] {
        assert!(cx.debug_bounds(zone).is_none());
    }
    cx.simulate_mouse_move(
        at + point(px(5.), px(0.)),
        None::<MouseButton>,
        Modifiers::none(),
    );
    tick(cx, 700);
    assert!(!fs.read_paths().contains(&path));
    tick(cx, 160);
    wait_overlay(cx, CARD);
    options(cx, &[("hover_text", "0")]);
    assert!(cx.debug_bounds(CARD).is_none() && cx.debug_bounds("hover-name-1").is_none());
    options(cx, &[]);
    crate::theme::set_classic(false);
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "Windows local volume")]
fn classic_blowup_tracks_a_hold_not_a_click_or_drag(cx: &mut TestAppContext) {
    let (_fs, view, cx) = folder(cx);
    const BIG: &str = "classic-blowup";
    let left = MouseButton::Left;
    let plain = Modifiers::none();
    assert!(cx.debug_bounds("blowup-icon-5").is_none());
    options(cx, &[("mouse_blowup", "1"), ("hover_images", "0")]);
    let at = cx.debug_bounds("blowup-icon-5").unwrap().center();
    cx.simulate_mouse_down(at, left, plain);
    cx.simulate_mouse_up(at, left, plain);
    tick(cx, 250);
    assert!(cx.debug_bounds(BIG).is_none());
    cx.simulate_mouse_down(at, left, plain);
    tick(cx, 120);
    assert!(cx.debug_bounds(BIG).is_none());
    tick(cx, 40);
    wait_overlay(cx, BIG);
    let outside = point(px(1150.), px(750.));
    cx.simulate_mouse_up(outside, left, plain);
    cx.run_until_parked();
    assert!(cx.debug_bounds(BIG).is_none());
    assert!(view.update(cx, |v, _| selected_names(v)).is_empty());
    let label = cx.debug_bounds("name:f.svg").unwrap().center();
    cx.simulate_click(label, plain);
    assert_eq!(view.update(cx, |v, _| selected_names(v)), ["f.svg"]);

    // Both loaded preview surfaces use the same gesture, without toggling Quick Look.
    view.update(cx, |v, cx| {
        v.display.preview_pane = true;
        cx.notify();
    });
    wait_until_app(cx, &view, "picture", |v, cx| {
        v.preview
            .read(cx)
            .shown()
            .is_some_and(|p| matches!(p.body, crate::explorer::PreviewBody::Image { .. }))
    });
    for surface in ["preview-frame", "ql-image"] {
        if surface == "ql-image" {
            cx.simulate_keystrokes("space");
        }
        cx.run_until_parked();
        let center = cx.debug_bounds(surface).unwrap().center();
        cx.simulate_mouse_down(center, left, plain);
        tick(cx, 160);
        wait_overlay(cx, BIG);
        cx.simulate_mouse_up(outside, left, plain);
        cx.run_until_parked();
        assert!(cx.debug_bounds(BIG).is_none());
        assert_eq!(
            view.update(cx, |v, _| v.quick_look.open),
            surface == "ql-image"
        );
    }
    cx.simulate_keystrokes("escape");
    tick(cx, 400);
    let at = cx.debug_bounds("blowup-icon-5").unwrap().center();
    let to = at + point(px(30.), px(0.));
    cx.simulate_mouse_down(at, left, plain);
    cx.simulate_mouse_move(to, left, plain);
    tick(cx, 250);
    assert!(cx.debug_bounds(BIG).is_none());
    cx.simulate_mouse_up(to, left, plain);
    options(cx, &[]);
    crate::theme::set_classic(false);
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "Windows local volume")]
fn classic_preview_switch_invalidates_the_same_quick_look_item(cx: &mut TestAppContext) {
    use crate::explorer::PreviewBody;
    let (_fs, view, cx) = folder(cx);
    options(cx, &[("preview_text", "0")]);
    cx.simulate_keystrokes("space");
    let disabled = |v: &Explorer, cx: &App| {
        v.preview
            .read(cx)
            .shown()
            .is_some_and(|p| matches!(p.body, PreviewBody::Nothing))
    };
    wait_until_app(cx, &view, "disabled text", disabled);
    options(cx, &[("hover_text", "0")]);
    wait_until_app(cx, &view, "enabled text", |v, cx| {
        v.preview
            .read(cx)
            .shown()
            .is_some_and(|p| matches!(p.body, PreviewBody::Text { .. }))
    });
    options(cx, &[("preview_text", "0")]);
    wait_until_app(cx, &view, "disabled again", disabled);
    options(cx, &[]);
    crate::theme::set_classic(false);
}
