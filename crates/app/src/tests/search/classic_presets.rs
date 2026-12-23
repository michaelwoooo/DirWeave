use super::*;
use crate::explorer::scope::Scope;

#[gpui::test]
fn classic_branch_view_flattens_files_sorts_filters_and_leaves(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\branch", vec![dir("src"), file("a.txt", 3)]);
    fs.insert_dir(r"C:\branch\src", vec![dir("deep"), file("a.txt", 9)]);
    fs.insert_dir(r"C:\branch\src\deep", vec![file("b.ini", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\branch");
    wait_until(cx, &view, "load", loaded(r"C:\branch"));
    view.update_in(cx, Explorer::toggle_branch_view);
    wait_until(cx, &view, "flat files", |v| final_hits(v).len() == 3);
    click_drawn(cx, "search-header-size");
    view.update_in(cx, |v, window, cx| {
        assert!(v.branch_view_active());
        assert_eq!(final_hits(v), [r"src\a.txt", "a.txt", r"src\deep\b.ini"]);
        v.classic_set_filter("ext:ini".into(), window, cx);
    });
    wait_until(cx, &view, "branch filter", |v| {
        final_hits(v) == [r"src\deep\b.ini"]
    });
    let data = view.update(cx, |v, cx| v.capture_search_preset(cx).unwrap());
    view.update_in(cx, Explorer::toggle_branch_view);
    view.update_in(cx, |v, window, cx| {
        assert!(!v.branch_view_active());
        assert_eq!(v.scope(), Scope::Here);
        assert!(v.query.is_empty());
        assert!(v.run_search_preset(&data, window, cx));
        assert!(v.branch_view_active());
    });
    wait_until(cx, &view, "branch replay", |v| {
        final_hits(v) == [r"src\deep\b.ini"]
    });
    cx.simulate_keystrokes("escape");
    view.update(cx, |v, _| {
        assert!(!v.branch_view_active());
        assert!(!v.search.mode);
        assert_eq!(v.current_path(), Some(Path::new(r"C:\branch")));
    });
}

#[gpui::test]
fn classic_search_preset_replays_scope_and_query_relative_to_current_folder(
    cx: &mut TestAppContext,
) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\first", vec![dir("src"), file("test.ini", 2)]);
    fs.insert_dir(r"C:\first\src", vec![file("prefs.toml", 2)]);
    fs.insert_dir(r"C:\second", vec![dir("lib"), file("readme.txt", 2)]);
    fs.insert_dir(
        r"C:\second\lib",
        vec![file("config.ini", 2), file("setup.exe", 3)],
    );
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\first");
    wait_until(cx, &view, "load", loaded(r"C:\first"));
    view.update_in(cx, |v, window, cx| {
        assert!(v.capture_search_preset(cx).is_none());
        assert!(v.run_search_preset("config", window, cx));
    });
    wait_until(cx, &view, "config search", |v| final_hits(v).len() == 2);
    let data = view.update(cx, |v, cx| {
        let data = v.capture_search_preset(cx).unwrap();
        assert!(!data.contains("first"));
        v.navigate(PathBuf::from(r"C:\second"), NavKind::New, cx);
        data
    });
    wait_until(cx, &view, "second folder", loaded(r"C:\second"));
    view.update_in(cx, |v, window, cx| {
        assert!(v.run_search_preset(&data, window, cx));
        assert_eq!(v.scope(), Scope::Subfolders);
        assert!(!v.branch_view_active());
    });
    wait_until(cx, &view, "saved conditions", |v| {
        final_hits(v) == [r"lib\config.ini"]
    });
    view.update_in(cx, |v, window, cx| {
        assert!(!v.run_search_preset("malformed", window, cx));
        assert_eq!(final_hits(v), [r"lib\config.ini"]);
        assert!(v.run_search_preset("exe", window, cx));
        assert_eq!(v.query, "ext:exe");
    });
    wait_until(cx, &view, "replacement preset", |v| {
        final_hits(v) == [r"lib\setup.exe"]
    });
    view.update_in(cx, |v, window, cx| {
        assert!(v.run_search_preset(r#"{"scope":"here","query":"readme"}"#, window, cx));
        assert_eq!(v.scope(), Scope::Here);
        assert_eq!(v.query, "readme");
        assert_eq!(v.view().unwrap().len(), 1);
    });
}

#[gpui::test]
fn classic_search_preset_does_not_enable_global_search(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\disabled", vec![file("notes.txt", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\disabled");
    wait_until(cx, &view, "load", loaded(r"C:\disabled"));
    view.update_in(cx, |v, window, cx| {
        assert!(v.run_search_preset(r#"{"scope":"computer","query":"notes"}"#, window, cx));
        assert_eq!(v.scope(), Scope::Computer);
    });
    cx.run_until_parked();
    view.update(cx, |v, cx| {
        assert!(v.search.results.is_none());
        assert!(
            !crate::settings::SettingsStore::global(cx)
                .read(cx)
                .settings
                .global_search
        );
        assert!(
            !crate::global_search::GlobalSearch::global(cx).is_some_and(|g| g.read(cx).enabled())
        );
    });
}

#[gpui::test]
fn classic_branch_sort_includes_files_beyond_ordinary_hits(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    let count = arke_core::search::MAX_HITS + 17;
    fs.insert_dir(
        r"C:\large",
        (0..count)
            .map(|i| file(&format!("f{i}.txt"), i as u64))
            .collect(),
    );
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\large");
    wait_until(cx, &view, "load", loaded(r"C:\large"));
    view.update_in(cx, Explorer::toggle_branch_view);
    wait_until(cx, &view, "complete listing", |v| {
        v.search
            .results
            .as_ref()
            .is_some_and(|r| !r.searching && r.hits.len() == count)
    });
    click_drawn(cx, "search-header-size");
    wait_until(cx, &view, "descending size", |v| {
        v.search
            .results
            .as_ref()
            .is_some_and(|r| r.hits[0].entry.size == (count - 1) as u64)
    });
    click_drawn(cx, "search-header-size");
    wait_until(cx, &view, "ascending size", |v| {
        v.search
            .results
            .as_ref()
            .is_some_and(|r| r.hits[0].entry.size == 0)
    });
}
