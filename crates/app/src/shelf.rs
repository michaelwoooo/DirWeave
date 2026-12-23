//! The shelf: files and folders collected from anywhere, to copy or move together later.
//!
//! - Items are paths only; nothing is copied until an action runs ("Copy here", "Move here", or
//!   dragging items out of the shelf).
//! - Items that no longer exist stay listed as missing until removed. Existence is rechecked on a
//!   background thread (on activation, after file operations, when the shelf opens).
//! - Items moved out of the shelf leave it once the move is done; copies stay.
//! - Kept across restarts in `%APPDATA%\Arke\shelf.json`, read and written on background threads
//!   only (like the folder views; see `folder_views.rs` for why it isn't in `settings.json`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use arke_core::Fs;
use gpui::{App, AppContext, Context, Entity, Global, Task};
use serde::{Deserialize, Serialize};

use crate::folder_views::folder_key;

mod paper;
pub(crate) use paper::PaperError;

pub(crate) fn paper_label(key: &'static str) -> &'static str {
    let chinese = rust_i18n::locale().starts_with("zh");
    include_str!("shelf/paper.tsv")
        .lines()
        .find_map(|line| {
            let mut fields = line.split('\t');
            if fields.next()? != key {
                return None;
            }
            fields.nth(usize::from(!chinese))
        })
        .unwrap_or(key)
}

/// A burst of changes becomes one write.
const SAVE_DELAY: Duration = Duration::from_millis(400);
/// Most items kept; adding past this drops the oldest.
pub(crate) const MAX_ITEMS: usize = 2000;
/// Written into the file so a later format can tell old files apart.
const FILE_VERSION: u32 = 2;

/// One item on the shelf.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ShelfItem {
    pub(crate) path: PathBuf,
    #[serde(default)]
    pub(crate) is_dir: bool,
    /// Gone from its folder at the last check (not stored)
    #[serde(skip)]
    pub(crate) missing: bool,
}

/// The items themselves, without GPUI or files.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Shelf {
    items: Vec<ShelfItem>,
}

impl Shelf {
    pub(crate) fn items(&self) -> &[ShelfItem] {
        &self.items
    }

    pub(crate) const fn len(&self) -> usize {
        self.items.len()
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn position(&self, path: &Path) -> Option<usize> {
        let key = folder_key(path);
        self.items.iter().position(|i| folder_key(&i.path) == key)
    }

    #[cfg(test)]
    pub(crate) fn contains(&self, path: &Path) -> bool {
        self.position(path).is_some()
    }

    /// Adds items in order, skipping ones already there (same path in any case or spelling).
    /// Returns how many were new. Past [`MAX_ITEMS`] the oldest go.
    pub(crate) fn add(&mut self, paths: impl IntoIterator<Item = (PathBuf, bool)>) -> usize {
        self.collect_paths(paths, true)
    }

    fn collect_paths(
        &mut self,
        paths: impl IntoIterator<Item = (PathBuf, bool)>,
        evict: bool,
    ) -> usize {
        let mut seen: HashSet<String> = self.items.iter().map(|i| folder_key(&i.path)).collect();
        let mut added = 0;
        for (path, is_dir) in paths {
            if !evict && self.items.len() >= MAX_ITEMS {
                break;
            }
            if seen.insert(folder_key(&path)) {
                self.items.push(ShelfItem {
                    path,
                    is_dir,
                    missing: false,
                });
                added += 1;
            }
        }
        if evict {
            let over = self.items.len().saturating_sub(MAX_ITEMS);
            self.items.drain(..over);
        }
        added
    }

    /// Removes one item. Returns whether it was there.
    pub(crate) fn remove(&mut self, path: &Path) -> bool {
        let Some(ix) = self.position(path) else {
            return false;
        };
        self.items.remove(ix);
        true
    }

    pub(crate) fn clear(&mut self) {
        self.items.clear();
    }

    /// Paths of the items that still exist, for copying or moving.
    pub(crate) fn present(&self) -> Vec<PathBuf> {
        self.items
            .iter()
            .filter(|i| !i.missing)
            .map(|i| i.path.clone())
            .collect()
    }

    /// Applies an existence check: `found` holds each checked item's key ([`folder_key`], made by
    /// the checking thread) and `Some(is_dir)` for items that exist. Items in `moved` (moved out
    /// of the shelf) that are gone now leave it. Returns whether anything changed that is stored
    /// in the file.
    ///
    /// Runs on the UI thread, so each item's key is made once: looking items up one by one made
    /// every other item's key again, which took half a second with a full shelf (#1648).
    fn apply_check(&mut self, found: &[(String, Option<bool>)], moved: &HashSet<String>) -> bool {
        let index: HashMap<String, usize> = self
            .items
            .iter()
            .enumerate()
            .map(|(ix, item)| (folder_key(&item.path), ix))
            .collect();
        let mut leaves = vec![false; self.items.len()];
        let mut stored_changed = false;
        for (key, state) in found {
            let Some(&ix) = index.get(key) else {
                continue;
            };
            if leaves[ix] {
                continue;
            }
            match state {
                None if moved.contains(key) => {
                    leaves[ix] = true;
                    stored_changed = true;
                }
                None => self.items[ix].missing = true,
                Some(is_dir) => {
                    let item = &mut self.items[ix];
                    item.missing = false;
                    stored_changed |= item.is_dir != *is_dir;
                    item.is_dir = *is_dir;
                }
            }
        }
        let mut leaves = leaves.into_iter();
        self.items.retain(|_| !leaves.next().unwrap_or(false));
        stored_changed
    }
}

/// Errors reading or writing the shelf file. Logged, never shown.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ShelfError {
    /// The file exists but could not be read.
    #[error("could not read {}: {source}", .path.display())]
    Read {
        /// The file being read.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// The file is not a shelf file.
    #[error("{} is not a shelf file: {source}", .path.display())]
    Parse {
        /// The file being read.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: serde_json::Error,
    },
    #[error("invalid or unsupported shelf file: {}", .0.display())]
    Invalid(PathBuf),
    /// The items could not be serialized.
    #[error("could not encode the shelf: {0}")]
    Encode(#[source] serde_json::Error),
    /// The file could not be written.
    #[error("could not write {}: {source}", .path.display())]
    Write {
        /// The file being written.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredFile {
    version: u32,
    #[serde(flatten)]
    original: Shelf,
    folders: Vec<paper::Folder>,
    active: u64,
    #[serde(skip)]
    last_id: u64,
}

impl Default for StoredFile {
    fn default() -> Self {
        Self {
            version: FILE_VERSION,
            original: Shelf::default(),
            folders: Vec::new(),
            active: 0,
            last_id: 0,
        }
    }
}

/// The v1 shelf tolerated individual malformed items. A damaged v2 collection or an
/// unknown version must not be silently replaced by the next write.
fn parse(bytes: &[u8], path: &Path) -> Result<StoredFile, ShelfError> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|source| ShelfError::Parse {
            path: path.to_path_buf(),
            source,
        })?;
    let invalid = || ShelfError::Invalid(path.to_path_buf());
    if value.get("version").and_then(serde_json::Value::as_u64) == Some(u64::from(FILE_VERSION)) {
        let mut file: StoredFile =
            serde_json::from_value(value).map_err(|source| ShelfError::Parse {
                path: path.to_path_buf(),
                source,
            })?;
        let mut ids = HashSet::from([0]);
        for folder in &file.folders {
            if !ids.insert(folder.id) {
                return Err(invalid());
            }
            file.last_id = file.last_id.max(folder.id);
        }
        if !ids.contains(&file.active) {
            file.active = 0;
        }
        return Ok(file);
    }
    if !value.is_object()
        || value.get("version").is_some_and(|v| v.as_u64() != Some(1))
        || value.get("folders").is_some()
    {
        return Err(invalid());
    }
    let items: Vec<ShelfItem> = value
        .get("items")
        .and_then(serde_json::Value::as_array)
        .map_or_default(|list| {
            list.iter()
                .filter_map(|v| serde_json::from_value(v.clone()).ok())
                .collect()
        });
    let mut shelf = Shelf::default();
    shelf.add(items.into_iter().map(|i| (i.path, i.is_dir)));
    Ok(StoredFile {
        original: shelf,
        ..StoredFile::default()
    })
}

/// Reads the file; a missing file is an empty shelf.
fn load(path: &Path) -> Result<StoredFile, ShelfError> {
    match std::fs::read(path) {
        Ok(bytes) => parse(&bytes, path),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(StoredFile::default()),
        Err(source) => Err(ShelfError::Read {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Writes through a temporary file and a rename.
fn save(path: &Path, file: &StoredFile) -> Result<(), ShelfError> {
    let write_err = |source| ShelfError::Write {
        path: path.to_path_buf(),
        source,
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(write_err)?;
    }
    let json = serde_json::to_vec_pretty(file).map_err(ShelfError::Encode)?;
    let tmp = path.with_extension("json.tmp");
    arke_core::fs::replace_file(path, &tmp, json).map_err(write_err)
}

/// `%APPDATA%\Arke\shelf.json`, next to the settings.
pub(crate) fn default_path() -> Option<PathBuf> {
    crate::paths::roaming_file("shelf.json")
}

/// The app-wide shelf, shared by every window and tab.
pub(crate) struct ShelfStore {
    file: StoredFile,
    path: Option<PathBuf>,
    /// The file has been read
    loaded: bool,
    /// Cleared or removed before the file arrived: those changes win over the file
    edited: bool,
    /// Keys of items being moved out; they leave once gone from their old place
    moving: HashMap<u64, HashSet<String>>,
    changes: u64,
    written: Arc<parking_lot::Mutex<u64>>,
    _quit: Option<gpui::Subscription>,
    save_task: Option<Task<()>>,
    check_task: Option<Task<()>>,
}

struct GlobalShelf(Entity<ShelfStore>);

impl Global for GlobalShelf {}

impl ShelfStore {
    /// Creates the shelf and reads the file in the background. `None` keeps it in memory only
    /// (tests, benchmarks).
    pub(crate) fn init(path: Option<PathBuf>, cx: &mut App) -> Entity<Self> {
        let store = cx.new(|cx| Self {
            file: StoredFile::default(),
            path: path.clone(),
            loaded: path.is_none(),
            edited: false,
            moving: HashMap::new(),
            changes: 0,
            written: Arc::default(),
            _quit: path
                .is_some()
                .then(|| cx.on_app_quit(Self::save_before_quit)),
            save_task: None,
            check_task: None,
        });
        cx.set_global(GlobalShelf(store.clone()));
        let Some(path) = path else {
            return store;
        };
        let (tx, rx) = flume::bounded(1);
        crate::explorer::spawn_thread("shelf-load", move || {
            let _ = tx.send(load(&path));
        });
        let weak = store.downgrade();
        cx.spawn(async move |cx| match rx.recv_async().await {
            Ok(Ok(file)) => {
                let _ = weak.update(cx, |store, cx| store.finish_loading(file, cx));
            }
            Ok(Err(err)) => log::warn!("{err}"),
            Err(_) => {}
        })
        .detach();
        store
    }

    /// The app-wide shelf; in memory only if nothing set it up (GPUI tests).
    pub(crate) fn global(cx: &mut App) -> Entity<Self> {
        match cx.try_global::<GlobalShelf>() {
            Some(g) => g.0.clone(),
            None => Self::init(None, cx),
        }
    }

    /// The app-wide shelf if it exists, for read-only use.
    pub(crate) fn global_ref(cx: &App) -> Option<&Self> {
        cx.try_global::<GlobalShelf>().map(|g| g.0.read(cx))
    }

    /// Items added before the file arrived go after the loaded ones; a clear or removal in the
    /// meantime drops the file's items.
    fn finish_loading(&mut self, mut loaded: StoredFile, cx: &mut Context<Self>) {
        let pending = self.edited || !self.file.original.is_empty();
        if pending {
            // Until loading finishes the only visible collection is the original shelf.
            loaded.active = 0;
            if self.edited {
                loaded.original = std::mem::take(&mut self.file.original);
            } else {
                loaded.original.add(
                    self.file
                        .original
                        .items
                        .drain(..)
                        .map(|i| (i.path, i.is_dir)),
                );
            }
        }
        self.file = loaded;
        self.loaded = true;
        if pending {
            self.schedule_save(cx);
        }
        cx.notify();
    }

    pub(crate) fn shelf(&self) -> &Shelf {
        self.file
            .get(self.file.active)
            .unwrap_or(&self.file.original)
    }

    fn shelf_mut(&mut self) -> &mut Shelf {
        self.file
            .get_mut(self.file.active)
            .expect("active collection")
    }

    /// Adds items; returns how many were new.
    pub(crate) fn add(
        &mut self,
        paths: impl IntoIterator<Item = (PathBuf, bool)>,
        cx: &mut Context<Self>,
    ) -> usize {
        let evict = self.active_id() == 0;
        let added = self.shelf_mut().collect_paths(paths, evict);
        if added > 0 {
            self.schedule_save(cx);
            cx.notify();
        }
        added
    }

    pub(crate) fn remove(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.shelf_mut().remove(path) {
            if let Some(moving) = self.moving.get_mut(&self.file.active) {
                moving.remove(&folder_key(path));
            }
            self.edited = true;
            self.schedule_save(cx);
            cx.notify();
        }
    }

    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
        if !self.shelf().is_empty() {
            self.shelf_mut().clear();
            self.moving.remove(&self.file.active);
            self.edited = true;
            self.schedule_save(cx);
            cx.notify();
        }
    }

    /// These items are being moved somewhere; once the move is done (and they're gone from the
    /// old place) they leave the shelf.
    pub(crate) fn note_moving(&mut self, paths: &[PathBuf]) {
        let keys: HashSet<_> = self
            .shelf()
            .items()
            .iter()
            .map(|i| folder_key(&i.path))
            .collect();
        self.moving.entry(self.file.active).or_default().extend(
            paths
                .iter()
                .map(|p| folder_key(p))
                .filter(|key| keys.contains(key)),
        );
    }

    /// Never scan idle collections. A transfer started on a different collection still
    /// needs its own completion check even if the user has since switched folders.
    pub(crate) fn recheck(&mut self, fs: Arc<dyn Fs>, cx: &mut Context<Self>) {
        let mut ids = vec![self.file.active];
        ids.extend(
            self.moving
                .keys()
                .copied()
                .filter(|id| *id != self.file.active),
        );
        let checks: Vec<_> = ids
            .into_iter()
            .filter_map(|id| {
                let shelf = self.file.get(id)?;
                (!shelf.is_empty()).then(|| {
                    (
                        id,
                        shelf
                            .items
                            .iter()
                            .map(|i| i.path.clone())
                            .collect::<Vec<_>>(),
                    )
                })
            })
            .collect();
        if checks.is_empty() {
            return;
        }
        let (tx, rx) = flume::bounded(1);
        crate::explorer::spawn_thread("shelf-check", move || {
            for (id, paths) in checks {
                let found: Vec<_> = paths
                    .into_iter()
                    .map(|p| {
                        let state = fs.stat(&p).ok().map(|e| e.is_dir_like());
                        (folder_key(&p), state)
                    })
                    .collect();
                if tx.send((id, found)).is_err() {
                    break;
                }
            }
        });
        self.check_task = Some(cx.spawn(async move |this, cx| {
            while let Ok((id, found)) = rx.recv_async().await {
                let _ = this.update(cx, |store, cx| store.checked(id, &found, cx));
            }
        }));
    }

    fn checked(&mut self, id: u64, found: &[(String, Option<bool>)], cx: &mut Context<Self>) {
        let Some(shelf) = self.file.get_mut(id) else {
            return;
        };
        let mut moving = self.moving.remove(&id).unwrap_or_default();
        let before = shelf.clone();
        let stored = shelf.apply_check(found, &moving);
        let changed = *shelf != before;
        // An earlier check can finish before a move. Only paths actually reported
        // missing can leave the set; unrelated or later transfers stay pending.
        for (key, state) in found {
            if state.is_none() {
                moving.remove(key);
            }
        }
        if !moving.is_empty() {
            self.moving.insert(id, moving);
        }
        if stored {
            self.edited = true;
            self.schedule_save(cx);
        }
        if changed {
            cx.notify();
        }
    }

    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        if !self.loaded || self.path.is_none() {
            return;
        }
        self.changes += 1;
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            if let Ok(save) = this.read_with(cx, |store, _| store.pending_save()) {
                cx.background_executor()
                    .spawn(async move {
                        save();
                    })
                    .await;
            }
        }));
    }

    fn pending_save(&self) -> impl FnOnce() + Send + use<> {
        let path = self.path.clone();
        let file = self.file.clone();
        let change = self.changes;
        let written = Arc::clone(&self.written);
        move || {
            let Some(path) = path else {
                return;
            };
            let mut written = written.lock();
            if *written >= change {
                return;
            }
            match save(&path, &file) {
                Ok(()) => *written = change,
                Err(error) => log::warn!("{error}"),
            }
        }
    }

    fn save_before_quit(&mut self, cx: &mut Context<Self>) -> impl Future<Output = ()> + use<> {
        let pending = self.save_task.take().map(|_| self.pending_save());
        let background = cx.background_executor().clone();
        async move {
            if let Some(save) = pending {
                background
                    .spawn(async move {
                        save();
                    })
                    .await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    /// What the checking thread hands over for one item.
    fn checked(path: &str, state: Option<bool>) -> (String, Option<bool>) {
        (folder_key(Path::new(path)), state)
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "Windows folder names ignore case")]
    fn adds_once_in_order() {
        let mut shelf = Shelf::default();
        assert_eq!(
            shelf.add([(p(r"C:\a\x.txt"), false), (p(r"D:\b"), true)]),
            2
        );
        // Same path in another case or with a trailing separator: not added again.
        assert_eq!(
            shelf.add([
                (p(r"c:\A\X.TXT"), false),
                (p(r"D:\b\"), true),
                (p(r"E:\c"), false)
            ]),
            1
        );
        let paths: Vec<_> = shelf.items().iter().map(|i| i.path.clone()).collect();
        assert_eq!(paths, [p(r"C:\a\x.txt"), p(r"D:\b"), p(r"E:\c")]);
        assert!(shelf.remove(Path::new(r"C:\A\x.txt")));
        assert!(!shelf.remove(Path::new(r"C:\a\x.txt")));
        assert_eq!(shelf.len(), 2);
        shelf.clear();
        assert!(shelf.is_empty());
    }

    #[test]
    fn keeps_at_most_the_newest_items() {
        let mut shelf = Shelf::default();
        shelf.add((0..MAX_ITEMS + 5).map(|n| (p(&format!(r"C:\f{n}")), false)));
        assert_eq!(shelf.len(), MAX_ITEMS);
        assert_eq!(shelf.items()[0].path, p(r"C:\f5"));
    }

    #[test]
    fn missing_items_stay_unless_moved_away() {
        let mut shelf = Shelf::default();
        shelf.add([
            (p(r"C:\kept"), false),
            (p(r"C:\gone"), false),
            (p(r"C:\moved"), false),
            (p(r"C:\now_dir"), false),
        ]);
        let moved: HashSet<String> = [folder_key(Path::new(r"C:\moved"))].into();
        let changed = shelf.apply_check(
            &[
                checked(r"C:\kept", Some(false)),
                checked(r"C:\gone", None),
                checked(r"C:\moved", None),
                checked(r"C:\now_dir", Some(true)),
            ],
            &moved,
        );
        assert!(changed);
        let state: Vec<_> = shelf
            .items()
            .iter()
            .map(|i| (i.path.clone(), i.missing, i.is_dir))
            .collect();
        assert_eq!(
            state,
            [
                (p(r"C:\kept"), false, false),
                (p(r"C:\gone"), true, false),
                (p(r"C:\now_dir"), false, true),
            ]
        );
        assert_eq!(shelf.present(), [p(r"C:\kept"), p(r"C:\now_dir")]);
        // Back again: no longer missing.
        shelf.apply_check(&[checked(r"C:\gone", Some(false))], &HashSet::new());
        assert!(!shelf.items()[1].missing);
    }

    /// #1648: a check of a full shelf took half a second on the UI thread, since every item
    /// looked its place up by making the keys of the others again. The work has to grow with the
    /// items, not with their square.
    #[test]
    fn applying_a_check_makes_each_key_a_few_times_only() {
        const COUNT: usize = 300;
        let mut shelf = Shelf::default();
        shelf.add((0..COUNT).map(|n| (p(&format!(r"C:\f{n}")), false)));
        let found: Vec<_> = (0..COUNT)
            .map(|n| checked(&format!(r"C:\f{n}"), Some(n % 2 == 0)))
            .collect();
        crate::folder_views::KEY_CALLS.with(|calls| calls.set(0));
        shelf.apply_check(&found, &HashSet::new());
        let made = crate::folder_views::KEY_CALLS.with(std::cell::Cell::get);
        assert!(made <= 4 * COUNT, "{made} keys for {COUNT} items");
        assert!(shelf.items()[0].is_dir && !shelf.items()[1].is_dir);
    }

    #[test]
    fn file_round_trip_skips_bad_items() {
        let tmp_dir = tempfile::tempdir().unwrap();
        let dir = tmp_dir.path().to_path_buf();
        let file = dir.join("shelf.json");
        let mut shelf = Shelf::default();
        shelf.add([(p(r"C:\a b\c.txt"), false), (p(r"\\nas\share\d"), true)]);
        let book = StoredFile {
            original: shelf.clone(),
            ..StoredFile::default()
        };
        save(&file, &book).unwrap();
        assert_eq!(load(&file).unwrap().original, shelf);
        std::fs::write(
            &file,
            br#"{"version":1,"items":[{"path":"C:\\ok"},{"nope":1},{"path":"C:\\ok"}]}"#,
        )
        .unwrap();
        let loaded = load(&file).unwrap().original;
        assert_eq!(loaded.len(), 1, "bad and repeated items are skipped");
        assert!(!loaded.items()[0].is_dir);
        assert!(load(&dir.join("absent.json")).unwrap().original.is_empty());
    }
}
