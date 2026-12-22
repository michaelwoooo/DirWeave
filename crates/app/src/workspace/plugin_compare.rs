//! Snapshot the two visible panes on the UI thread. Selection and launch order are
//! physical left/right, not active/peer, including the independent Classic decks.
use super::Workspace;
use crate::explorer::Explorer;
use crate::plugins::Problem;
use crate::settings::SettingsStore;
use gpui::{App, Context};
use std::path::PathBuf;
use std::sync::Arc;

struct Side {
    dir: Option<PathBuf>,
    selected: Option<PathBuf>,
}

impl Side {
    fn read(view: &Explorer, folders: bool) -> Result<Self, Problem> {
        if view.off_disk() || view.current_path() != view.display_path() {
            return Err(Problem::Unsupported);
        }
        let dir = view.current_path().map(PathBuf::from);
        if folders {
            return Ok(Self {
                dir,
                selected: None,
            });
        }
        let selected = view.compare_selection()?;
        if view.search.mode && selected.is_none() {
            return Err(Problem::Selection);
        }
        Ok(Self { dir, selected })
    }
}

fn pair(left: Side, right: Side) -> Result<[PathBuf; 2], Problem> {
    let same_name = |dir: Option<PathBuf>, path: &std::path::Path| -> Result<PathBuf, Problem> {
        Ok(dir
            .ok_or(Problem::Pair)?
            .join(path.file_name().ok_or(Problem::Selection)?))
    };
    let paths = match (left.selected, right.selected) {
        (Some(a), Some(b)) => [a, b],
        (None, None) => [
            left.dir.ok_or(Problem::Pair)?,
            right.dir.ok_or(Problem::Pair)?,
        ],
        (Some(a), None) => {
            let b = same_name(right.dir, &a)?;
            [a, b]
        }
        (None, Some(b)) => [same_name(left.dir, &b)?, b],
    };
    if arke_core::path::same(&paths[0], &paths[1]) {
        return Err(Problem::Same);
    }
    Ok(paths)
}

impl Workspace {
    pub(crate) fn comparison_paths(
        &self,
        folders: bool,
        cx: &App,
    ) -> Result<[PathBuf; 2], Problem> {
        if self.page_shown() || self.edit.is_some() {
            return Err(Problem::Pair);
        }
        let tab = &self.tabs[self.active];
        let [left, right] = if let Some(indices) = self.classic_pair() {
            indices.map(|i| self.tabs[i].view())
        } else if tab.is_split() {
            [&tab.panes[0].view, &tab.panes[1].view]
        } else {
            return Err(Problem::Pair);
        };
        if [left, right]
            .iter()
            .any(|v| self.page_icon(v.entity_id()).is_some())
        {
            return Err(Problem::Pair);
        }
        pair(
            Side::read(left.read(cx), folders)?,
            Side::read(right.read(cx), folders)?,
        )
    }

    pub(super) fn plugin_compare(&self, folders: bool, cx: &mut Context<Self>) {
        if self.page_shown() || self.edit.is_some() {
            return;
        }
        let view = self.active_view().clone();
        let s = &SettingsStore::global(cx).read(cx).settings;
        let catalog = Arc::clone(&s.plugins);
        let paths = if s.plugins_enabled && s.compare_enabled {
            self.comparison_paths(folders, cx)
        } else {
            Err(Problem::Disabled)
        };
        let show = |e: &mut Explorer, problem: Problem, cx: &mut Context<Explorer>| {
            e.notice.text = Some(problem.message().into_owned());
            cx.notify();
        };
        let paths = match paths {
            Ok(paths) => paths,
            Err(problem) => {
                view.update(cx, |e, cx| show(e, problem, cx));
                return;
            }
        };
        let view = view.downgrade();
        let shell = Arc::clone(&self.services.shell);
        let (tx, rx) = flume::bounded(1);
        crate::explorer::spawn_thread("compare-plugin", move || {
            let result = if paths
                .iter()
                .all(|p| !arke_core::site::off_disk(p) && shell.is_local_disk(p))
            {
                crate::plugins::compare(&catalog, paths, shell.as_ref())
            } else {
                Err(Problem::Unsupported)
            };
            let _ = tx.send(result);
        });
        cx.spawn(async move |_, cx| {
            if let Ok(Err(problem)) = rx.recv_async().await {
                let _ = view.update(cx, |e, cx| show(e, problem, cx));
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn side(dir: &str, selected: Option<&str>) -> Side {
        Side {
            dir: Some(dir.into()),
            selected: selected.map(PathBuf::from),
        }
    }
    #[test]
    fn pairs_folders_selections_and_one_sided_names_without_swapping() {
        let a = r"C:\First";
        let b = r"D:\Second";
        let l = PathBuf::from(a).join("one.txt");
        let r = PathBuf::from(b).join("two.txt");
        let pick = |dir: &str, file: &PathBuf| side(dir, file.to_str());
        assert_eq!(
            pair(side(a, None), side(b, None)).unwrap(),
            [PathBuf::from(a), PathBuf::from(b)]
        );
        assert_eq!(
            pair(pick(a, &l), pick(b, &r)).unwrap(),
            [l.clone(), r.clone()]
        );
        assert_eq!(
            pair(side(a, None), pick(b, &r)).unwrap(),
            [PathBuf::from(a).join("two.txt"), r]
        );
        assert_eq!(
            pair(pick(a, &l), side(b, None)).unwrap(),
            [l, PathBuf::from(b).join("one.txt")]
        );
        assert_eq!(pair(side(a, None), side(a, None)), Err(Problem::Same));
    }
}
