use super::*;
use crate::explorer::scope::Scope;
use crate::global_search::{GlobalSearch, Roots};
use crate::plugins::IndexSource;
use arke_core::index::{IndexHit, Overlay, Seen};
use arke_core::index_query::Query;
use std::sync::atomic::AtomicBool;

#[derive(Default)]
struct Server {
    attempts: AtomicU32,
    ready: AtomicBool,
    failures: AtomicU32,
    queries: AtomicU32,
    count: AtomicU32,
}

struct Provider(Arc<Server>, Vec<PathBuf>);

impl IndexSource for Provider {
    fn name(&self) -> &'static str {
        "Everything"
    }
    fn roots(&self) -> &[PathBuf] {
        &self.1
    }
    fn count(&self) -> usize {
        self.0.count.load(Ordering::SeqCst) as usize
    }
    fn running(&self) -> bool {
        self.0.ready.load(Ordering::SeqCst)
    }
    fn search(
        &self,
        query: &Query,
        limit: usize,
        hidden: bool,
        _: &AtomicBool,
    ) -> Result<Vec<IndexHit>, &'static str> {
        self.0.queries.fetch_add(1, Ordering::SeqCst);
        if !self.running()
            || self
                .0
                .failures
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok()
        {
            return Err("unavailable");
        }
        let mut items = Overlay::default();
        items.record(
            r"C:\invoice-fast.txt".into(),
            Some(Seen::of(&file("invoice-fast.txt", 42))),
        );
        Ok(items.apply(Vec::new(), query, limit, hidden))
    }
}

fn first_query<'a>(
    cx: &'a mut TestAppContext,
    server: &Arc<Server>,
    use_everything: bool,
) -> (
    Entity<Explorer>,
    Entity<GlobalSearch>,
    &'a mut VisualTestContext,
) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\", vec![dir("work"), file("invoice-local.txt", 3)]);
    fs.insert_dir(r"C:\work", vec![]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs.clone(), shell.clone(), r"C:\work");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\work"));
    if !use_everything {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx)
                .update(cx, |s, cx| s.update(|st| st.search_everything = false, cx));
        });
    }
    let server = server.clone();
    let roots = Roots::WithProvider(
        vec![r"C:\".into()],
        Arc::new(move || {
            server.attempts.fetch_add(1, Ordering::SeqCst);
            if !server.ready.load(Ordering::SeqCst) {
                return None;
            }
            Some(Box::new(Provider(server.clone(), vec![r"C:\".into()])))
        }),
    );
    let global = cx.update(|_, cx| GlobalSearch::init(fs, shell, roots, None, cx));
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("invoice");
    view.update(cx, |v, cx| v.set_scope(Scope::Computer, cx));
    cx.update(|_, cx| GlobalSearch::enable(cx));
    (view, global, cx)
}

#[gpui::test]
fn changing_queries_reuses_the_native_index(cx: &mut TestAppContext) {
    let server = Arc::new(Server::default());
    server.ready.store(true, Ordering::SeqCst);
    let (view, global, cx) = first_query(cx, &server, false);
    wait_until(cx, &view, "native result", |v| {
        final_hits(v) == [r"C:\invoice-local.txt"]
    });
    let native = cx.update(|_, cx| GlobalSearch::local_service(cx).unwrap());
    for (query, expected) in [
        ("work", r"C:\work"),
        ("txt", r"C:\invoice-local.txt"),
        ("invoice", r"C:\invoice-local.txt"),
    ] {
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(query);
        wait_until(cx, &view, "new results", |v| {
            v.query == query && final_hits(v) == [expected]
        });
        assert!(cx.update(|_, cx| Arc::ptr_eq(&native, &GlobalSearch::local_service(cx).unwrap())));
        assert_eq!(global.update(cx, |g, _| g.provider_name()), None);
    }
    assert_eq!(server.attempts.load(Ordering::SeqCst), 0);
    assert_eq!(server.queries.load(Ordering::SeqCst), 0);
}

#[gpui::test]
fn ready_provider_handles_first_query_without_starting_a_walk(cx: &mut TestAppContext) {
    let server = Arc::new(Server::default());
    server.count.store(3, Ordering::SeqCst);
    server.ready.store(true, Ordering::SeqCst);
    let (view, _, cx) = first_query(cx, &server, true);
    wait_until_ticking(cx, &view, "first result", |v| {
        final_hits(v) == [r"C:\invoice-fast.txt"]
    });
    assert!(cx.update(|_, cx| GlobalSearch::local_service(cx).is_none()));
    assert_eq!(server.attempts.load(Ordering::SeqCst), 1);
    assert_eq!(server.queries.load(Ordering::SeqCst), 1);
}

#[gpui::test]
fn late_provider_replays_the_first_query_even_with_the_same_count(cx: &mut TestAppContext) {
    let server = Arc::new(Server::default());
    let (view, global, cx) = first_query(cx, &server, true);
    wait_until_app(cx, &view, "native result", |v, cx| {
        global.read(cx).total_count().is_some() && final_hits(v) == [r"C:\invoice-local.txt"]
    });
    let native = cx.update(|_, cx| GlobalSearch::local_service(cx).unwrap());
    let count = global.update(cx, |g, _| g.total_count().unwrap());
    server.count.store(count as u32, Ordering::SeqCst);
    wait_until(cx, &view, "automatic retry", |_| {
        server.attempts.load(Ordering::SeqCst) >= 2
    });
    assert!(cx.update(|_, cx| Arc::ptr_eq(&native, &GlobalSearch::local_service(cx).unwrap())));
    server.ready.store(true, Ordering::SeqCst);
    wait_until_ticking(cx, &view, "first query replayed", |v| {
        final_hits(v) == [r"C:\invoice-fast.txt"]
    });
    assert_eq!(global.update(cx, |g, _| g.total_count()), Some(count));
    assert!(cx.update(|_, cx| GlobalSearch::local_service(cx).is_none()));
    assert_eq!(server.queries.load(Ordering::SeqCst), 1);
}

#[gpui::test]
fn transient_failure_retries_without_switching_indexes(cx: &mut TestAppContext) {
    let server = Arc::new(Server::default());
    server.ready.store(true, Ordering::SeqCst);
    server.failures.store(1, Ordering::SeqCst);
    let (view, _, cx) = first_query(cx, &server, true);
    wait_until_ticking(cx, &view, "query recovered", |v| {
        final_hits(v) == [r"C:\invoice-fast.txt"]
    });
    assert_eq!(server.attempts.load(Ordering::SeqCst), 1);
    assert_eq!(server.queries.load(Ordering::SeqCst), 2);
    assert!(cx.update(|_, cx| GlobalSearch::local_service(cx).is_none()));
}

#[gpui::test]
fn clearing_and_retyping_keeps_the_provider_even_when_busy(cx: &mut TestAppContext) {
    let server = Arc::new(Server::default());
    server.ready.store(true, Ordering::SeqCst);
    let (view, global, cx) = first_query(cx, &server, true);
    wait_until_ticking(cx, &view, "first result", |v| {
        final_hits(v) == [r"C:\invoice-fast.txt"]
    });
    let original = cx.update(|_, cx| GlobalSearch::local_index(cx).unwrap());
    for word in ["invoice", "fast", "invoice"] {
        cx.simulate_keystrokes("ctrl-a backspace");
        cx.run_until_parked();
        assert!(view.update(cx, |v, _| v.query.is_empty() && final_hits(v).is_empty()));
        let before = server.queries.load(Ordering::SeqCst);
        for ch in word.chars() {
            cx.simulate_input(&ch.to_string());
        }
        wait_until_ticking(cx, &view, "latest edit only", |v| {
            v.query == word && final_hits(v) == [r"C:\invoice-fast.txt"]
        });
        assert_eq!(server.queries.load(Ordering::SeqCst), before + 1);
    }
    server.failures.store(2, Ordering::SeqCst);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("missing");
    wait_until_ticking(cx, &view, "both attempts failed", |v| {
        v.search
            .results
            .as_ref()
            .is_some_and(|r| r.errors == 1 && r.hits.is_empty())
    });
    assert_eq!(server.queries.load(Ordering::SeqCst), 6);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("invoice");
    wait_until_ticking(cx, &view, "next query succeeds", |v| {
        final_hits(v) == [r"C:\invoice-fast.txt"]
    });
    assert_eq!(
        global.update(cx, |g, _| g.provider_name()),
        Some("Everything")
    );
    assert_eq!(server.attempts.load(Ordering::SeqCst), 1);
    assert!(cx.update(|_, cx| Arc::ptr_eq(&original, &GlobalSearch::local_index(cx).unwrap())));
}

#[gpui::test]
fn provider_exit_falls_back_then_reconnects(cx: &mut TestAppContext) {
    let server = Arc::new(Server::default());
    server.ready.store(true, Ordering::SeqCst);
    let (view, global, cx) = first_query(cx, &server, true);
    wait_until_ticking(cx, &view, "first result", |v| {
        final_hits(v) == [r"C:\invoice-fast.txt"]
    });
    server.ready.store(false, Ordering::SeqCst);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("txt");
    wait_until_ticking(cx, &view, "native fallback", |v| {
        final_hits(v) == [r"C:\invoice-local.txt"]
    });
    assert_eq!(global.update(cx, |g, _| g.provider_name()), None);
    server.ready.store(true, Ordering::SeqCst);
    wait_until_ticking(cx, &view, "provider recovered", |v| {
        final_hits(v) == [r"C:\invoice-fast.txt"]
    });
    assert!(cx.update(|_, cx| GlobalSearch::local_service(cx).is_none()));
}

#[gpui::test]
#[ignore = "requires a running Everything and an indexed DIRWEAVE_TEST_FIXTURE"]
fn live_everything_reuses_index_across_edits(cx: &mut TestAppContext) {
    use crate::platform::everything::Source;
    use arke_core::index::BuildRules;
    let fixture = PathBuf::from(std::env::var_os("DIRWEAVE_TEST_FIXTURE").unwrap());
    let word = fixture.file_stem().unwrap().to_str().unwrap();
    let drives = crate::platform::sys::fixed_drive_roots();
    let source = Source::detect(&drives, BuildRules::default()).unwrap();
    let covered = source.roots().to_vec();
    println!(
        "Everything covers {} drives, {} items",
        covered.len(),
        source.count()
    );
    let roots = Roots::WithProvider(
        covered.clone(),
        Arc::new(move || Some(Box::new(Source::detect(&covered, BuildRules::default())?))),
    );
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\work", vec![]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs.clone(), shell.clone(), r"C:\work");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\work"));
    let global = cx.update(|_, cx| GlobalSearch::init(fs, shell, roots, None, cx));
    cx.dispatch_action(FocusFilter);
    cx.simulate_input(word);
    view.update(cx, |v, cx| v.set_scope(Scope::Computer, cx));
    cx.update(|_, cx| GlobalSearch::enable(cx));
    let found =
        |v: &Explorer| v.query == word && final_hits(v).iter().any(|h| Path::new(h) == fixture);
    wait_until_ticking(cx, &view, "fixture from Everything", found);
    let original = cx.update(|_, cx| GlobalSearch::local_index(cx).unwrap());
    for _ in 0..5 {
        cx.simulate_keystrokes("ctrl-a backspace");
        cx.simulate_input("a");
        cx.executor().advance_clock(Duration::from_millis(120));
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-a backspace");
        for ch in word.chars() {
            cx.simulate_input(&ch.to_string());
        }
        wait_until_ticking(cx, &view, "fixture after retyping", found);
        assert_eq!(
            global.update(cx, |g, _| g.provider_name()),
            Some("Everything")
        );
        assert!(cx.update(|_, cx| Arc::ptr_eq(&original, &GlobalSearch::local_index(cx).unwrap())));
        assert!(cx.update(|_, cx| GlobalSearch::local_service(cx).is_none()));
    }
}

#[gpui::test]
fn disabling_search_discards_a_late_connection(cx: &mut TestAppContext) {
    let server = Arc::new(Server::default());
    let (view, global, cx) = first_query(cx, &server, true);
    wait_until(cx, &view, "native fallback", |v| {
        final_hits(v) == [r"C:\invoice-local.txt"]
    });
    let local = cx.update(|_, cx| GlobalSearch::local_index(cx).unwrap());
    let weak = Arc::downgrade(&local);
    drop(local);
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx)
            .update(cx, |s, cx| s.update(|st| st.global_search = false, cx));
    });
    server.ready.store(true, Ordering::SeqCst);
    wait_until_app(cx, &view, "old worker released", |v, cx| {
        !global.read(cx).enabled() && weak.upgrade().is_none() && final_hits(v).is_empty()
    });
    assert_eq!(server.queries.load(Ordering::SeqCst), 0);
    assert!(cx.update(|_, cx| GlobalSearch::local_index(cx).is_none()));
}

#[gpui::test]
fn leaving_pc_search_does_not_resurrect_a_cancelled_query(cx: &mut TestAppContext) {
    let server = Arc::new(Server::default());
    let (view, global, cx) = first_query(cx, &server, true);
    wait_until(cx, &view, "native fallback", |v| {
        final_hits(v) == [r"C:\invoice-local.txt"]
    });
    view.update(cx, |v, cx| v.set_scope(Scope::Here, cx));
    server.count.store(2, Ordering::SeqCst);
    server.ready.store(true, Ordering::SeqCst);
    wait_until_app(cx, &view, "reconnected", |_, cx| {
        global.read(cx).provider_name().is_some()
    });
    assert_eq!(server.queries.load(Ordering::SeqCst), 0);
    assert_eq!(view.update(cx, |v, _| v.scope()), Scope::Here);
}
