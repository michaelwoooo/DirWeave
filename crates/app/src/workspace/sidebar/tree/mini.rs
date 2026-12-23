//! A projection of open panes and the ordinary recent-folder list. No directory listing or
//! second history: clearing Recent, disabling it, or moving the profile also applies here.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use arke_core::path::{key, key_within};
use gpui::Context;

use super::{
    SettingsStore, Sidebar, SidebarSection, child_name, in_this_pc, marked_in_tree, theme,
};

#[derive(Default)]
pub(super) struct MiniTree {
    roots: Vec<PathBuf>,
    paths: Vec<PathBuf>,
    current: Option<PathBuf>,
    pub(super) children: HashMap<PathBuf, Rc<[PathBuf]>>,
    pub(super) folded: HashSet<PathBuf>,
}

impl Sidebar {
    pub(in crate::workspace::sidebar) fn sync_mini_tree(&mut self, cx: &mut Context<Self>) {
        if !theme::classic() || !crate::xy_style::current().flag("mini_tree", false) {
            self.tree.mini = None;
            return;
        }
        let Some(view) = &self.props.view else {
            return;
        };
        if self.tree.mini.is_none() {
            if let Some(cancel) = self.follow_cancel.take() {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            // Full-tree following may have been interrupted halfway down this same path.
            self.followed = None;
        }
        let current = self.here(cx);
        let store = SettingsStore::global(cx);
        let settings = &store.read(cx).settings;
        let mapped = settings.is_hidden(SidebarSection::Network);
        let roots = view
            .read(cx)
            .places
            .iter()
            .filter(|p| in_this_pc(p.kind, mapped) && !settings.is_place_hidden(&p.path))
            .map(|p| &p.path);
        let panes = self
            .props
            .tabs
            .rows
            .iter()
            .flat_map(|tab| tab.folders.iter().flatten());
        let history = settings.recent.iter().take(if settings.remember_folders {
            crate::settings::RECENT_MAX
        } else {
            0
        });
        let mini = self.tree.mini.get_or_insert_with(MiniTree::default);
        if mini.refresh(roots, panes.chain(history), current.as_deref()) {
            self.reveal.set(settings.sidebar_follow);
        }
    }
}

impl MiniTree {
    /// Keep manual folds on redraw; only a move into a folded branch reveals it again.
    fn refresh<'a>(
        &mut self,
        roots: impl Iterator<Item = &'a PathBuf> + Clone,
        paths: impl Iterator<Item = &'a PathBuf> + Clone,
        current: Option<&Path>,
    ) -> bool {
        let moved = self.current.as_deref() != current;
        if !moved && roots.clone().eq(&self.roots) && paths.clone().eq(&self.paths) {
            return false;
        }
        self.roots = roots.cloned().collect();
        self.paths = paths.cloned().collect();
        self.current = current.map(Path::to_path_buf);
        // Prefer the active pane's spelling for case-insensitive aliases: the current-row
        // marker and the trace compare the displayed paths directly.
        self.children = branches(&self.roots, self.current.iter().chain(&self.paths));
        self.folded.retain(|dir| self.children.contains_key(dir));
        if moved && let Some(here) = current {
            for parent in marked_in_tree(here).ancestors().skip(1) {
                self.folded.remove(parent);
            }
        }
        true
    }
}

fn branches<'a>(
    roots: &[PathBuf],
    visits: impl Iterator<Item = &'a PathBuf>,
) -> HashMap<PathBuf, Rc<[PathBuf]>> {
    let mut roots: Vec<_> = roots.iter().map(|dir| (key(dir), dir)).collect();
    // A profile or cloud root wins over the containing drive, just as in the full tree.
    roots.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    let mut nodes = HashMap::<PathBuf, Vec<PathBuf>>::new();
    let mut spelling = HashMap::new();
    for path in visits {
        let here = marked_in_tree(path);
        let name = key(&here);
        let Some((root_key, root)) = roots.iter().find(|(r, _)| key_within(&name, r)) else {
            continue;
        };
        let mut parent = root.to_path_buf();
        nodes.entry(parent.clone()).or_default();
        // Keep the recursive renderer bounded even for very deep paths in imported sessions.
        let mut tail = Vec::new();
        for dir in here.ancestors().take(64) {
            let id = key(dir);
            if id == *root_key || !key_within(&id, root_key) {
                break;
            }
            tail.push((id, dir));
        }
        for (id, dir) in tail.into_iter().rev() {
            let child = spelling.entry(id).or_insert_with(|| {
                nodes
                    .entry(parent.to_owned())
                    .or_default()
                    .push(dir.to_owned());
                nodes.entry(dir.to_owned()).or_default();
                dir.to_owned()
            });
            parent.clone_from(child);
        }
    }
    nodes
        .into_iter()
        .map(|(dir, mut children)| {
            children.sort_by(|a, b| {
                arke_core::sort::natural_cmp(
                    &child_name(a).to_lowercase(),
                    &child_name(b).to_lowercase(),
                )
            });
            (dir, children.into())
        })
        .collect()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn mini_tree_combines_panes_and_history_under_the_closest_visible_root() {
        let roots = [r"C:\", r"C:\Cloud", r"D:\", r"F:\"].map(PathBuf::from);
        let tabs = [r"C:\Work\v10", r"D:\Assets", r"C:\Cloud\Local"].map(PathBuf::from);
        let recent = [
            r"C:\work\v2",
            r"c:\WORK\v10",
            r"archive://D:/Assets/bundle.zip!/a/b",
            r"E:\offline",
        ]
        .map(PathBuf::from);
        let mut mini = MiniTree::default();
        let here = Path::new(r"C:\Work\v10");
        mini.refresh(roots.iter(), tabs.iter().chain(&recent), Some(here));
        assert_eq!(
            mini.children[Path::new(r"C:\")].as_ref(),
            [PathBuf::from(r"C:\Work")]
        );
        assert_eq!(
            mini.children[Path::new(r"C:\Work")].as_ref(),
            [PathBuf::from(r"C:\work\v2"), here.to_owned()]
        );
        assert_eq!(
            mini.children[Path::new(r"C:\Cloud")].as_ref(),
            [tabs[2].clone()]
        );
        assert!(mini.children[Path::new(r"D:\Assets")].is_empty());
        assert!(!mini.children.contains_key(Path::new(r"F:\")));
        assert!(!mini.children.contains_key(Path::new(r"E:\offline")));
        mini.folded.insert(PathBuf::from(r"C:\Work"));
        assert!(!mini.refresh(roots.iter(), tabs.iter().chain(&recent), Some(here)));
        assert!(mini.folded.contains(Path::new(r"C:\Work")));
        mini.refresh(roots.iter(), tabs.iter(), Some(Path::new(r"C:\Work\v11")));
        assert!(mini.folded.is_empty());
        assert!(!mini.children.contains_key(Path::new(r"C:\work\v2")));
    }
}
