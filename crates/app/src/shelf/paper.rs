//! The unnamed shelf remains collection zero, with its items in the old top-level field.
use super::{Shelf, ShelfStore, StoredFile};
use gpui::Context;
use serde::{Deserialize, Serialize};

pub(crate) const MAX_FOLDERS: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Folder {
    pub(super) id: u64,
    pub(super) name: String,
    #[serde(flatten)]
    pub(super) shelf: Shelf,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum PaperError {
    InvalidName,
    Duplicate,
    Limit,
    Unavailable,
}

impl StoredFile {
    pub(super) fn get(&self, id: u64) -> Option<&Shelf> {
        if id == 0 {
            Some(&self.original)
        } else {
            self.folders.iter().find(|f| f.id == id).map(|f| &f.shelf)
        }
    }

    pub(super) fn get_mut(&mut self, id: u64) -> Option<&mut Shelf> {
        if id == 0 {
            Some(&mut self.original)
        } else {
            self.folders
                .iter_mut()
                .find(|f| f.id == id)
                .map(|f| &mut f.shelf)
        }
    }

    pub(super) fn select(&mut self, id: u64) -> bool {
        if self.get(id).is_none() {
            return false;
        }
        self.active = id;
        true
    }

    /// IDs are never recycled during a session: a late file check cannot touch a
    /// replacement collection even if it has the same name and paths.
    fn name_folder(&mut self, rename: Option<u64>, name: &str) -> Result<(), PaperError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return Err(PaperError::InvalidName);
        }
        let folded = name.to_lowercase();
        if self
            .folders
            .iter()
            .any(|f| Some(f.id) != rename && f.name.to_lowercase() == folded)
        {
            return Err(PaperError::Duplicate);
        }
        if let Some(id) = rename {
            let folder = self
                .folders
                .iter_mut()
                .find(|f| f.id == id)
                .ok_or(PaperError::Unavailable)?;
            folder.name = name.to_owned();
        } else {
            if self.folders.len() >= MAX_FOLDERS {
                return Err(PaperError::Limit);
            }
            self.last_id = self.last_id.checked_add(1).ok_or(PaperError::Limit)?;
            self.folders.push(Folder {
                id: self.last_id,
                name: name.to_owned(),
                shelf: Shelf::default(),
            });
            self.active = self.last_id;
        }
        Ok(())
    }

    fn discard(&mut self, id: u64) -> bool {
        let Some(ix) = self.folders.iter().position(|f| f.id == id) else {
            return false;
        };
        self.folders.remove(ix);
        if self.active == id {
            self.active = 0;
        }
        true
    }
}

impl ShelfStore {
    pub(crate) const fn active_id(&self) -> u64 {
        self.file.active
    }

    pub(crate) fn paper_folders(&self) -> impl Iterator<Item = (u64, &str, usize)> {
        self.file
            .folders
            .iter()
            .map(|f| (f.id, f.name.as_str(), f.shelf.len()))
    }

    pub(crate) fn active_name(&self) -> Option<&str> {
        self.file
            .folders
            .iter()
            .find(|f| f.id == self.active_id())
            .map(|f| f.name.as_str())
    }

    pub(crate) const fn original_count(&self) -> usize {
        self.file.original.len()
    }

    pub(crate) fn select_folder(&mut self, id: u64, cx: &mut Context<Self>) -> bool {
        if !self.loaded || !self.file.select(id) {
            return false;
        }
        self.schedule_save(cx);
        cx.notify();
        true
    }

    pub(crate) fn name_folder(
        &mut self,
        rename: Option<u64>,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), PaperError> {
        if !self.loaded {
            return Err(PaperError::Unavailable);
        }
        self.file.name_folder(rename, name)?;
        self.schedule_save(cx);
        cx.notify();
        Ok(())
    }

    pub(crate) fn discard_folder(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.loaded && self.file.discard(id) {
            self.moving.remove(&id);
            self.schedule_save(cx);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn paper_folders_preserve_the_old_shelf_and_the_active_collection() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("shelf.json");
        let shared = root.path().join("shared.txt");
        std::fs::write(&shared, b"original").unwrap();
        let mut book =
            crate::shelf::parse(br#"{"version":1,"items":[{"path":"legacy.txt"}]}"#, &file)
                .unwrap();
        book.name_folder(None, "Release").unwrap();
        let release = book.active;
        book.get_mut(release)
            .unwrap()
            .add([(shared.clone(), false)]);
        book.name_folder(None, "Source").unwrap();
        let source = book.active;
        book.get_mut(source)
            .unwrap()
            .add([(shared.clone(), false), (PathBuf::from("src"), true)]);
        assert!(book.select(release));
        crate::shelf::save(&file, &book).unwrap();
        let mut restored = crate::shelf::load(&file).unwrap();
        assert_eq!(restored.active, release);
        assert_eq!(restored.original.present(), [PathBuf::from("legacy.txt")]);
        assert_eq!(restored.get(release).unwrap().present(), [shared.clone()]);
        assert!(restored.discard(release));
        assert_eq!(restored.active, 0);
        assert_eq!(std::fs::read(&shared).unwrap(), b"original");
        assert_eq!(
            restored.get(source).unwrap().present(),
            [shared, PathBuf::from("src")]
        );
        restored.name_folder(None, "Next").unwrap();
        assert!(restored.active > source);
        assert!(crate::shelf::parse(br#"{"version":3,"items":[]}"#, &file).is_err());
        assert!(
            crate::shelf::parse(
                br#"{"version":2,"items":[],"folders":[{}],"active":0}"#,
                &file
            )
            .is_err()
        );
    }

    #[gpui::test]
    fn paper_folder_checks_stay_with_their_source_after_a_switch(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let store = ShelfStore::init(None, cx);
            store.update(cx, |store, cx| {
                let path = PathBuf::from("shared.txt");
                let missing = [(crate::folder_views::folder_key(&path), None)];
                store.name_folder(None, "First", cx).unwrap();
                let first = store.active_id();
                store.add([(path.clone(), false)], cx);
                store.note_moving(std::slice::from_ref(&path));
                store.name_folder(None, "Other", cx).unwrap();
                let other = store.active_id();
                store.add([(path.clone(), false)], cx);
                store.checked(first, &missing, cx);
                assert_eq!(store.shelf().present(), [path.clone()]);
                assert!(store.select_folder(first, cx));
                assert!(store.shelf().is_empty());
                store.discard_folder(other, cx);
                store.name_folder(None, "Other", cx).unwrap();
                store.add([(path.clone(), false)], cx);
                store.checked(other, &missing, cx);
                assert_eq!(store.shelf().present(), [path]);
            });
        });
    }

    #[test]
    fn named_folders_never_evict_previous_items_at_capacity() {
        let mut shelf = Shelf::default();
        let cap = crate::shelf::MAX_ITEMS;
        assert_eq!(
            shelf.collect_paths(
                (0..cap + 3).map(|i| (PathBuf::from(format!("file-{i}")), false)),
                false
            ),
            cap
        );
        assert_eq!(shelf.items()[0].path, PathBuf::from("file-0"));
        assert_eq!(
            shelf.collect_paths([(PathBuf::from("extra"), true)], false),
            0
        );
    }

    #[test]
    fn paper_folder_names_and_reference_removal_are_independent() {
        let mut book = StoredFile::default();
        let path = PathBuf::from("shared.txt");
        book.original.add([(path.clone(), false)]);
        book.name_folder(None, "  Package ").unwrap();
        let id = book.active;
        assert_ne!(id, 0);
        assert_eq!(book.folders[0].name, "Package");
        assert!(book.get(id).unwrap().is_empty());
        book.get_mut(id).unwrap().add([(path.clone(), false)]);
        assert_eq!(
            book.name_folder(None, "package"),
            Err(PaperError::Duplicate)
        );
        assert_eq!(
            book.name_folder(Some(id), "  "),
            Err(PaperError::InvalidName)
        );
        assert_eq!(
            book.name_folder(None, &"x".repeat(81)),
            Err(PaperError::InvalidName)
        );
        book.name_folder(Some(id), "Build").unwrap();
        assert!(book.select(0));
        assert!(!book.discard(0));
        assert!(book.select(id));
        assert!(book.discard(id));
        assert_eq!(book.active, 0);
        assert!(book.original.contains(&path));
        book.name_folder(None, "Build").unwrap();
        assert!(!book.select(id));
        assert!(book.get_mut(id).is_none());
        assert_ne!(book.active, id);
        assert!(book.get(book.active).unwrap().is_empty());
    }
}
