//! Sizes of selected folders worked out when asked (#991).
//!
//! Where the list doesn't work out folder sizes ("Calculate folder sizes" off, or a network
//! location), the selection's total in the status row counts files only. The row then says how
//! many selected folders it leaves out, with "Calculate" after it. A click walks just those
//! folders (the list's own queue and cache, `sizes.rs`); their sizes show in
//! the Size column and join the total as they come. Nothing else is walked, and nothing is
//! asked for again until the user clicks.
//!
//! - A size the preview pane was asked for (`preview/folder_total.rs`) joins them, and the pane
//!   takes over the ones worked out here.
//! - Leaving the folder, searching or F5 forgets them and stops the walk.
//! - A folder that couldn't be read isn't offered again in that folder.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::Context;

use super::Explorer;
use super::sizes::{FolderSize, SizeJob, SizeQueue, SizeResult, Subfolders};

/// The folder sizes asked for in the folder shown.
#[derive(Default)]
pub(super) struct AskedSizes {
    /// The folder they belong to.
    dir: Option<PathBuf>,
    /// By name: being worked out, known, or unreadable.
    sizes: HashMap<Arc<str>, FolderSize>,
    pending: HashMap<Arc<str>, Arc<SizeJob>>,
    queue: Option<Arc<SizeQueue>>,
    /// Bumped whenever `sizes` changes (the selection's totals are kept until it does).
    rev: u64,
}

impl AskedSizes {
    pub(super) const fn revision(&self) -> u64 {
        self.rev
    }

    /// Forgets them and stops the walks.
    fn clear(&mut self) {
        if let Some(queue) = self.queue.take() {
            queue.stop();
        }
        self.pending.clear();
        self.dir = None;
        if !self.sizes.is_empty() {
            self.sizes.clear();
            self.rev += 1;
        }
    }
}

impl Drop for AskedSizes {
    fn drop(&mut self) {
        self.clear();
    }
}

impl Explorer {
    /// What was asked for of subfolder `name`, as the Size column shows it.
    pub(super) fn asked_size(&self, name: &str) -> FolderSize {
        let here = self.model.as_ref().map(|m| m.path.as_path());
        if self.asked_sizes.dir.is_none() || self.asked_sizes.dir.as_deref() != here {
            return FolderSize::Unknown;
        }
        if let Some(job) = self.asked_sizes.pending.get(name) {
            return job.state();
        }
        self.asked_sizes
            .sizes
            .get(name)
            .copied()
            .unwrap_or(FolderSize::Unknown)
    }

    /// Whether the selection's total may offer to work out folder `name`: the list doesn't work
    /// out sizes here, and none was asked for (one that couldn't be read isn't offered again).
    pub(super) fn may_ask_size(&self, name: &str) -> bool {
        let Some(here) = self.model.as_ref().map(|m| m.path.as_path()) else {
            return false;
        };
        let asked = self.asked_sizes.dir.as_deref() == Some(here)
            && self.asked_sizes.sizes.contains_key(name);
        !self.search.mode && !self.folder_sizes.of(here) && !asked
    }

    pub(super) fn calculate_selected_sizes(&mut self, cx: &mut Context<Self>) {
        let (Some(model), Some(list)) = (&self.model, self.view()) else {
            return;
        };
        let items = list
            .iter()
            .filter(|e| {
                e.is_dir_like() && self.selection.contains(&e.name) && self.may_ask_size(&e.name)
            })
            .map(|e| (Arc::clone(&e.name), e.modified))
            .collect();
        self.ask_for_sizes(model.path.clone(), items, false, cx);
    }

    pub(super) fn ask_for_sizes(
        &mut self,
        dir: PathBuf,
        items: Subfolders,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        if items.is_empty() {
            return;
        }
        if self.asked_sizes.dir.as_ref() != Some(&dir) {
            self.asked_sizes.clear();
            self.asked_sizes.dir = Some(dir.clone());
        }
        let queue = self
            .asked_sizes
            .queue
            .clone()
            .unwrap_or_else(|| SizeQueue::new(self, dir, true, cx));
        self.asked_sizes.queue = Some(Arc::clone(&queue));
        let mut jobs = Vec::new();
        for (name, modified) in items {
            self.asked_sizes
                .sizes
                .insert(Arc::clone(&name), FolderSize::Queued);
            let job = SizeJob::new(Arc::clone(&name), modified, force);
            if let Some(old) = self.asked_sizes.pending.insert(name, Arc::clone(&job)) {
                old.cancel();
            }
            jobs.push(job);
        }
        self.asked_sizes.rev += 1;
        queue.enqueue(jobs, force, cx);
        cx.notify();
    }

    pub(super) fn handle_asked_size(
        &mut self,
        job: Arc<SizeJob>,
        result: SizeResult,
        cx: &mut Context<Self>,
    ) {
        let name = &job.name;
        if !self
            .asked_sizes
            .pending
            .get(name)
            .is_some_and(|pending| Arc::ptr_eq(pending, &job))
        {
            return;
        }
        self.asked_sizes.pending.remove(name);
        let Some(dir) = &self.asked_sizes.dir else {
            return;
        };
        let size = match result {
            SizeResult::Bytes(bytes) => {
                let path = dir.join(&**name);
                self.preview
                    .update(cx, |p, cx| p.take_folder_total(&path, bytes, cx));
                FolderSize::Known { bytes, fresh: true }
            }
            SizeResult::Timeout => FolderSize::TimedOut,
            SizeResult::Unreadable => FolderSize::Unreadable,
        };
        self.asked_sizes.sizes.insert(Arc::clone(name), size);
        self.asked_sizes.rev += 1;
        cx.notify();
    }

    /// The preview pane knows the size of the folder at `path`: the list and the totals show it
    /// too, when it is one of the rows and the list doesn't work out sizes here.
    pub(super) fn keep_asked_size(&mut self, path: &Path, bytes: u64, cx: &mut Context<Self>) {
        let Some(dir) = self.model.as_ref().map(|m| m.path.clone()) else {
            return;
        };
        if self.search.mode || self.folder_sizes.of(&dir) || !path.starts_with(&dir) {
            return;
        }
        let name = self.view().and_then(|list| {
            list.iter()
                .find(|e| e.is_dir_like() && dir.join(&*e.name) == path)
                .map(|e| Arc::clone(&e.name))
        });
        let Some(name) = name else {
            return;
        };
        if self.asked_sizes.dir.as_ref() != Some(&dir) {
            self.asked_sizes.clear();
            self.asked_sizes.dir = Some(dir);
        }
        self.asked_sizes
            .sizes
            .insert(name, FolderSize::Known { bytes, fresh: true });
        self.asked_sizes.rev += 1;
        cx.notify();
    }

    /// F5: the asked sizes go, also from the cache, so neither the list nor the preview pane
    /// takes them up again without a new walk.
    pub(super) fn refresh_asked_sizes(&mut self, cx: &mut Context<Self>) {
        if let Some(dir) = self.asked_sizes.dir.take() {
            let folders = self.asked_sizes.sizes.keys().map(|name| dir.join(&**name));
            super::sizes::outdate(folders, cx);
        }
        self.asked_sizes.clear();
    }

    /// Before each render: leaving the folder, or searching, forgets the asked sizes.
    pub(super) fn sync_asked_sizes(&mut self) {
        let here = self.model.as_ref().map(|m| m.path.as_path());
        if self.asked_sizes.dir.is_some()
            && (self.search.mode
                || self.asked_sizes.dir.as_deref() != here
                || here.is_some_and(|dir| self.folder_sizes.of(dir)))
        {
            self.asked_sizes.clear();
        }
    }
}
