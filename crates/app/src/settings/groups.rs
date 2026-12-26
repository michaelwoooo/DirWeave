//! Sidebar groups in display order. A subtree is one contiguous run of deeper rows;
//! neither JSON nesting nor the call stack grows with the number of levels.
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "StoredGroups")]
pub(crate) struct Groups {
    last_id: usize,
    rows: Vec<Entry>,
}

#[derive(Deserialize)]
struct StoredGroups {
    last_id: usize,
    rows: Vec<Entry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub(crate) id: usize,
    pub(crate) depth: usize,
    pub(crate) name: String,
    pub(crate) folded: bool,
    pub(crate) folder: Option<PathBuf>,
}

impl TryFrom<StoredGroups> for Groups {
    type Error = &'static str;

    fn try_from(stored: StoredGroups) -> Result<Self, Self::Error> {
        let mut ids = std::collections::HashSet::new();
        let mut max_depth = 0;
        for row in &stored.rows {
            if row.depth > max_depth
                || row.id == 0
                || row.id > stored.last_id
                || !ids.insert(row.id)
                || row.name.trim().is_empty()
                || (row.depth == 0 && row.folder.is_some())
                || row.folder.as_deref().is_some_and(|p| !p.is_absolute())
            {
                return Err("invalid sidebar group");
            }
            max_depth = row.depth + usize::from(row.folder.is_none());
        }
        Ok(Self {
            last_id: stored.last_id,
            rows: stored.rows,
        })
    }
}

impl Groups {
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub(crate) fn get(&self, id: usize) -> Option<&Entry> {
        self.rows.iter().find(|row| row.id == id)
    }

    pub(crate) fn sidebar(&self) -> impl Iterator<Item = &Entry> {
        let mut visible_depth = 0;
        self.rows.iter().filter(move |row| {
            if row.depth > visible_depth {
                return false;
            }
            visible_depth = row.depth + usize::from(!row.folded);
            true
        })
    }

    pub(crate) fn home(&self) -> impl Iterator<Item = &Entry> {
        self.rows.iter().filter(|row| row.depth <= 1)
    }

    fn subtree(&self, id: usize) -> Option<std::ops::Range<usize>> {
        let start = self.rows.iter().position(|r| r.id == id)?;
        let depth = self.rows[start].depth;
        let end = start
            + 1
            + self.rows[start + 1..]
                .iter()
                .take_while(|r| r.depth > depth)
                .count();
        Some(start..end)
    }

    fn destination(&self, parent: usize) -> Option<std::ops::Range<usize>> {
        let range = self.subtree(parent)?;
        self.rows[range.start].folder.is_none().then_some(range)
    }

    pub(crate) fn new_group(&mut self, parent: Option<usize>, name: &str) -> Option<usize> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        let id = self.last_id.checked_add(1)?;
        let (at, depth) = if let Some(parent) = parent {
            let range = self.destination(parent)?;
            self.rows[range.start].folded = false;
            (range.end, self.rows[range.start].depth + 1)
        } else {
            (self.rows.len(), 0)
        };
        self.last_id = id;
        self.rows.insert(
            at,
            Entry {
                id,
                name: name.into(),
                depth,
                folded: false,
                folder: None,
            },
        );
        Some(id)
    }

    pub(crate) fn add_folders(
        &mut self,
        parent: usize,
        paths: impl IntoIterator<Item = PathBuf>,
    ) -> Option<usize> {
        let range = self.destination(parent)?;
        let depth = self.rows[range.start].depth + 1;
        let mut seen: std::collections::HashSet<_> = self.rows[range.clone()]
            .iter()
            .filter(|r| r.depth == depth)
            .filter_map(|r| r.folder.as_deref().map(arke_core::path::key))
            .collect();
        let mut added = Vec::new();
        for path in paths {
            if !path.is_absolute()
                || path.to_str().is_none()
                || !seen.insert(arke_core::path::key(&path))
            {
                continue;
            }
            let Some(id) = self.last_id.checked_add(1) else {
                break;
            };
            self.last_id = id;
            added.push(Entry {
                id,
                name: arke_core::path::shown_name(&path),
                depth,
                folded: false,
                folder: Some(path),
            });
        }
        let last = added.last()?.id;
        self.rows[range.start].folded = false;
        self.rows.splice(range.end..range.end, added);
        Some(last)
    }

    pub(crate) fn rename(&mut self, id: usize, name: &str) {
        if !name.trim().is_empty()
            && let Some(row) = self.rows.iter_mut().find(|r| r.id == id)
        {
            row.name = name.trim().into();
        }
    }

    pub(crate) fn expand(&mut self, id: usize, expanded: bool) {
        if let Some(row) = self
            .rows
            .iter_mut()
            .find(|r| r.id == id && r.folder.is_none())
        {
            row.folded = !expanded;
        }
    }

    pub(crate) fn reveal(&mut self, id: usize) {
        let Some(index) = self.rows.iter().position(|r| r.id == id) else {
            return;
        };
        let mut depth = self.rows[index].depth;
        for row in self.rows[..=index].iter_mut().rev() {
            if row.depth == depth {
                row.folded = false;
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
        }
    }

    pub(crate) fn remove(&mut self, id: usize) {
        if let Some(range) = self.subtree(id) {
            self.rows.drain(range);
        }
    }

    pub(crate) fn follow_renames(&mut self, renames: &crate::workspace::Renames) {
        for entry in &mut self.rows {
            if let Some(path) = &mut entry.folder
                && let Some(new) = renames.rebased(path)
            {
                if entry.name == arke_core::path::shown_name(path) {
                    entry.name = arke_core::path::shown_name(&new);
                }
                *path = new;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use std::sync::Arc;

    #[test]
    fn deep_groups_round_trip_and_home_ignores_sidebar_folding() {
        let mut settings = Settings::default();
        let groups = Arc::make_mut(&mut settings.sidebar_groups);
        let root = groups.new_group(None, " Work ").unwrap();
        let mut parent = root;
        for n in 1..=160 {
            parent = groups.new_group(Some(parent), &n.to_string()).unwrap();
        }
        let other = groups.new_group(None, "Other").unwrap();
        groups.expand(root, false);
        assert_eq!(groups.sidebar().count(), 2);
        assert_eq!(
            groups.home().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["Work", "1", "Other"]
        );
        groups.reveal(parent);
        assert_eq!(groups.sidebar().count(), 162);
        let restored: Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(settings.sidebar_groups, restored.sidebar_groups);
        let groups = Arc::make_mut(&mut settings.sidebar_groups);
        groups.remove(root);
        assert_eq!(groups.sidebar().next().unwrap().id, other);
        assert_eq!(groups.sidebar().count(), 1);
    }

    #[test]
    fn shortcuts_are_leaves_and_unique_within_a_group() {
        let mut groups = Groups::default();
        let root = groups.new_group(None, "Work").unwrap();
        let path = std::env::temp_dir();
        let add = |g: &mut Groups, id| g.add_folders(id, [path.clone(), path.clone()]);
        let folder = add(&mut groups, root).unwrap();
        assert!(add(&mut groups, root).is_none());
        assert!(groups.new_group(Some(folder), "sub").is_none());
        let child = groups.new_group(Some(root), "sub").unwrap();
        assert!(add(&mut groups, child).is_some());
        groups.rename(child, "  ");
        assert_eq!(groups.get(child).unwrap().name, "sub");
        groups.remove(child);
        assert!(add(&mut groups, child).is_none());
        assert_eq!(groups.sidebar().count(), 2);
    }
}
