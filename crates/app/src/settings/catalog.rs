//! Local, explicitly saved shortcuts. A search stores parameters, never its results.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Catalog {
    pub(crate) visible: bool,
    pub(crate) searches_only: bool,
    pub(crate) presets_folded: bool,
    pub(crate) groups: Vec<Group>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Group {
    pub(crate) name: String,
    pub(crate) folded: bool,
    pub(crate) items: Vec<Shortcut>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Shortcut {
    pub(crate) name: String,
    pub(crate) target: Target,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Target {
    Folder(PathBuf),
    File(PathBuf),
    Search(String),
}

impl Catalog {
    pub(super) fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub(crate) fn add(&mut self, group: usize, shortcuts: Vec<Shortcut>) -> usize {
        let Some(group) = self.groups.get_mut(group) else {
            return 0;
        };
        let before = group.items.len();
        for item in shortcuts {
            if group.items.len() >= 256 {
                break;
            }
            if !group.items.iter().any(|old| old.target == item.target) {
                group.items.push(item);
            }
        }
        group.folded = false;
        group.items.len() - before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use std::sync::Arc;

    #[test]
    fn classic_catalog_round_trips_locally_but_cannot_import_a_launcher() {
        let mut s = Settings::fresh_profile();
        let c = Arc::make_mut(&mut s.catalog);
        c.groups.push(Group {
            name: "Build".into(),
            ..Default::default()
        });
        let file = Shortcut {
            name: "Tool".into(),
            target: Target::File(r"C:\demo\tool.exe".into()),
        };
        let preset = Shortcut {
            name: "Recent".into(),
            target: Target::Search("today".into()),
        };
        assert_eq!(c.add(0, vec![file.clone(), file, preset]), 2);
        let data = serde_json::to_vec(&s).unwrap();
        let restored: Settings = serde_json::from_slice(&data).unwrap();
        assert_eq!(s.catalog, restored.catalog);
        assert!(Settings::default().imported(restored).catalog.is_default());
        assert!(
            !serde_json::to_value(s.for_export())
                .unwrap()
                .as_object()
                .unwrap()
                .contains_key("catalog")
        );
        assert_eq!(s.imported(Settings::default()).catalog, s.catalog);
    }
}
