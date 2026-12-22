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
    fail_query: AtomicBool,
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
    fn search(
        &self,
        query: &Query,
        hits: Vec<IndexHit>,
        limit: usize,
        hidden: bool,
        _: &AtomicBool,
    ) -> Option<Vec<IndexHit>> {
        self.0.queries.fetch_add(1, Ordering::SeqCst);
        if self.0.fail_query.swap(false, Ordering::SeqCst) {
            return None;
        }
        let mut items = Overlay::default();
        items.record(
            r"C:\invoice-fast.txt".into(),
            Some(Seen::of(&file("invoice-fast.txt", 42))),
        );
        Some(items.apply(hits, query, limit, hidden))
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
    wait_until(cx, &view, "first result", |v| {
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
    wait_until(cx, &view, "first query replayed", |v| {
        final_hits(v) == [r"C:\invoice-fast.txt"]
    });
    assert_eq!(global.update(cx, |g, _| g.total_count()), Some(count));
    assert!(cx.update(|_, cx| GlobalSearch::local_service(cx).is_none()));
    assert_eq!(server.queries.load(Ordering::SeqCst), 1);
}

#[gpui::test]
fn failed_first_query_recovers_without_manual_rediscovery(cx: &mut TestAppContext) {
    let server = Arc::new(Server::default());
    server.ready.store(true, Ordering::SeqCst);
    server.count.store(2, Ordering::SeqCst);
    server.fail_query.store(true, Ordering::SeqCst);
    let (view, global, cx) = first_query(cx, &server, true);
    wait_until(cx, &view, "native fallback", |v| {
        final_hits(v) == [r"C:\invoice-local.txt"]
    });
    wait_until(cx, &view, "query recovered", |v| {
        final_hits(v) == [r"C:\invoice-fast.txt"]
    });
    assert_eq!(
        global.update(cx, |g, _| g.provider_name()),
        Some("Everything")
    );
    assert_eq!(server.queries.load(Ordering::SeqCst), 2);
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
