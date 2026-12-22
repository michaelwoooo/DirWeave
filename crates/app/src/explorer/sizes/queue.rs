//! Per-pane folder walks. A timed-out Windows directory read can still be inside the
//! kernel. Keep its slot until it returns, but don't let its late result replace a retry.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use arke_core::archive_path::in_archive;
use arke_core::fs::Fs;
use arke_core::index_service::IndexService;
use arke_core::site::off_disk;
use gpui::App;
use parking_lot::Mutex;

use super::{
    FolderSize, MAX_OUTSTANDING, SEED_DEPTH, SharedSizes, WALKS_AT_ONCE, archived_total, shared,
};
use crate::explorer::{AppEvent, Explorer, spawn_thread};

const STALL: Duration = Duration::from_secs(60);

pub(crate) enum SizeResult {
    Bytes(u64),
    Unreadable,
    Timeout,
}

pub(crate) struct SizeJob {
    pub(in crate::explorer) name: Arc<str>,
    modified: Option<SystemTime>,
    force: bool,
    cancel: Arc<AtomicBool>,
    started: AtomicBool,
    progress: AtomicBool,
}

impl SizeJob {
    pub(in crate::explorer) fn new(
        name: Arc<str>,
        modified: Option<SystemTime>,
        force: bool,
    ) -> Arc<Self> {
        Arc::new(Self {
            name,
            modified,
            force,
            cancel: Arc::default(),
            started: AtomicBool::new(false),
            progress: AtomicBool::new(false),
        })
    }

    pub(in crate::explorer) fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub(in crate::explorer) fn state(&self) -> FolderSize {
        if self.started.load(Ordering::Relaxed) {
            FolderSize::Computing
        } else {
            FolderSize::Queued
        }
    }
}

struct Active {
    job: Arc<SizeJob>,
    last: Instant,
}

#[derive(Default)]
struct Work {
    todo: VecDeque<Arc<SizeJob>>,
    active: Vec<Active>,
    workers: usize,
    watching: bool,
    stopped: bool,
}

pub(in crate::explorer) struct SizeQueue {
    dir: PathBuf,
    pub(in crate::explorer) reuse: bool,
    seeks: bool,
    fs: Arc<dyn Fs>,
    shared: Arc<SharedSizes>,
    tx: flume::Sender<AppEvent>,
    work: Mutex<Work>,
}

impl SizeQueue {
    pub(in crate::explorer) fn new(
        view: &Explorer,
        dir: PathBuf,
        reuse: bool,
        cx: &mut App,
    ) -> Arc<Self> {
        Arc::new(Self {
            seeks: view.media.read(cx).disk_seeks(&dir),
            dir,
            reuse,
            fs: Arc::clone(&view.services.fs),
            shared: shared(cx),
            tx: view.events_tx.clone(),
            work: Mutex::default(),
        })
    }

    pub(in crate::explorer) fn stop(&self) {
        let mut work = self.work.lock();
        work.stopped = true;
        work.todo.clear();
        for active in &work.active {
            active.job.cancel();
        }
    }

    pub(in crate::explorer) fn enqueue(
        self: &Arc<Self>,
        jobs: Vec<Arc<SizeJob>>,
        priority: bool,
        cx: &mut App,
    ) {
        let watch = {
            let mut work = self.work.lock();
            if priority {
                for job in jobs.into_iter().rev() {
                    work.todo.push_front(job);
                }
            } else {
                work.todo.extend(jobs);
            }
            !std::mem::replace(&mut work.watching, true)
        };
        self.pump(false, crate::global_search::GlobalSearch::local_service(cx));
        if watch {
            let weak = Arc::downgrade(self);
            cx.spawn(async move |cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let Some(queue) = weak.upgrade() else { return };
                    if !queue.check(Instant::now()) {
                        return;
                    }
                }
            })
            .detach();
        }
    }

    fn report(&self, job: Arc<SizeJob>, result: SizeResult) {
        let _ = self.tx.send(AppEvent::FolderSize { job, result });
    }

    pub(super) fn check(self: &Arc<Self>, now: Instant) -> bool {
        let mut work = self.work.lock();
        if work.stopped || (work.todo.is_empty() && work.active.is_empty() && work.workers == 0) {
            work.watching = false;
            return false;
        }
        for active in &mut work.active {
            let job = &active.job;
            if job.progress.swap(false, Ordering::Relaxed) {
                active.last = now;
            } else if now.saturating_duration_since(active.last) >= STALL
                && !job.cancel.swap(true, Ordering::Relaxed)
            {
                self.report(Arc::clone(job), SizeResult::Timeout);
            }
        }
        drop(work);
        self.pump(true, None);
        true
    }

    // On a seeking disk keep reads serial unless a sibling has been waiting for a tick.
    fn pump(self: &Arc<Self>, lagging: bool, mut index: Option<Arc<IndexService>>) {
        let mut work = self.work.lock();
        if work.stopped || work.todo.is_empty() {
            return;
        }
        let blocked = work
            .active
            .iter()
            .filter(|a| a.job.cancel.load(Ordering::Relaxed))
            .count();
        if blocked == MAX_OUTSTANDING {
            for job in work.todo.drain(..) {
                self.report(job, SizeResult::Timeout);
            }
            return;
        }
        let parallel =
            if !lagging && (self.seeks || index.as_ref().is_some_and(|s| s.status().live)) {
                1
            } else {
                WALKS_AT_ONCE
            };
        let needed = (work.active.len() + work.todo.len())
            .min(parallel + blocked)
            .min(MAX_OUTSTANDING);
        let start = needed.saturating_sub(work.workers);
        if work.workers > 0 {
            index = None;
        }
        work.workers += start;
        drop(work);
        for _ in 0..start {
            let mut worker = Worker {
                queue: Arc::clone(self),
                current: None,
                started: false,
                finished: false,
            };
            let source = index.take();
            spawn_thread("folder-sizes", move || worker.run(source));
        }
    }

    #[cfg(test)]
    pub(in crate::explorer) fn describe(&self) -> String {
        let w = self.work.lock();
        let state = format!(
            "todo={} workers={} active={} stopped={}",
            w.todo.len(),
            w.workers,
            w.active.len(),
            w.stopped
        );
        drop(w);
        state
    }
}

struct Worker {
    queue: Arc<SizeQueue>,
    current: Option<Arc<SizeJob>>,
    started: bool,
    finished: bool,
}

impl Worker {
    fn run(&mut self, mut index: Option<Arc<IndexService>>) {
        self.started = true;
        #[cfg(not(test))]
        crate::platform::sys::lower_io_priority();
        let queue = &self.queue;
        let mut indexed = HashMap::new();
        loop {
            let job = {
                let mut work = queue.work.lock();
                let Some(job) = work.todo.pop_front() else {
                    work.workers -= 1;
                    self.finished = true;
                    return;
                };
                if job.cancel.load(Ordering::Relaxed) {
                    continue;
                }
                work.active.push(Active {
                    job: Arc::clone(&job),
                    last: Instant::now(),
                });
                job
            };
            self.current = Some(Arc::clone(&job));
            if !job.force
                && let Some(service) = index.take()
                && let Some(sizes) = service.child_dir_sizes(&queue.dir, &job.cancel)
            {
                indexed = sizes
                    .into_iter()
                    .map(|(name, size)| (name.to_lowercase(), size.bytes))
                    .collect();
            }
            let path = queue.dir.join(&*job.name);
            let bytes = queue.measure(&job, &path, &indexed);
            let mut work = queue.work.lock();
            work.active.retain(|a| !Arc::ptr_eq(&a.job, &job));
            self.current = None;
            if job.cancel.load(Ordering::Relaxed) {
                continue;
            }
            drop(work);
            queue.report(job, bytes.map_or(SizeResult::Unreadable, SizeResult::Bytes));
        }
    }
}

impl SizeQueue {
    fn measure(&self, job: &SizeJob, path: &Path, indexed: &HashMap<String, u64>) -> Option<u64> {
        if job.cancel.load(Ordering::Relaxed) {
            return None;
        }
        if in_archive(path) {
            return archived_total(&*self.fs, path);
        }
        if off_disk(path) {
            return None;
        }
        if !job.force
            && let Some(&bytes) = indexed.get(&job.name.to_lowercase())
        {
            self.shared.put(path.to_owned(), bytes, job.modified);
            return Some(bytes);
        }
        let _slot = self.shared.walk_slot(&job.cancel)?;
        if job.cancel.load(Ordering::Relaxed) {
            return None;
        }
        job.started.store(true, Ordering::Relaxed);
        let _ = self.tx.send(AppEvent::SizeActivity);
        if self.reuse
            && !job.force
            && let Some(bytes) = self.shared.reusable(path, job.modified)
        {
            return Some(bytes);
        }
        let size = arke_core::dirsize::dir_size_tree_with_progress(
            &*self.fs,
            path,
            SEED_DEPTH,
            &job.cancel,
            &mut |sub| {
                if !job.cancel.load(Ordering::Relaxed) && !sub.size.partial {
                    self.shared.put(sub.path, sub.size.bytes, sub.modified);
                }
            },
            &mut || job.progress.store(true, Ordering::Relaxed),
        )?;
        if job.cancel.load(Ordering::Relaxed) || size.partial {
            return None;
        }
        self.shared.put(path.to_owned(), size.bytes, job.modified);
        Some(size.bytes)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        let mut work = self.queue.work.lock();
        work.workers -= 1;
        if let Some(job) = self.current.take() {
            work.active.retain(|a| !Arc::ptr_eq(&a.job, &job));
            if !job.cancel.load(Ordering::Relaxed) {
                self.queue.report(job, SizeResult::Unreadable);
            }
        }
        if !self.started && work.workers == 0 {
            for job in work.todo.drain(..) {
                self.queue.report(job, SizeResult::Unreadable);
            }
        }
        drop(work);
        if self.started {
            self.queue.pump(false, None);
        }
    }
}
