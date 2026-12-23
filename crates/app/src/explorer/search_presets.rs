//! Classic search favorites keep the query syntax, not paths, results or absolute timestamps.

use arke_core::index_query::{Clock, Query};
use gpui::{App, Context, Window};
use serde::{Deserialize, Serialize};

use super::Explorer;
use super::scope::{PanelItem, Scope};

#[derive(Serialize, Deserialize)]
struct Preset {
    scope: Scope,
    query: String,
    #[serde(default)]
    branch: bool,
}

impl Preset {
    fn decode(data: &str) -> Option<Self> {
        let query = match data {
            "today" => "file: dm:today",
            "last30" => "file: dm:30min",
            "exe" => "ext:exe",
            "config" => "ext:ini;cfg;conf;config;json;toml;yaml;yml;xml;properties;env",
            "large" => "size:>1gb",
            _ => return serde_json::from_str(data).ok(),
        };
        Some(Self {
            scope: Scope::Subfolders,
            query: query.to_owned(),
            branch: false,
        })
    }

    fn valid(&self) -> bool {
        if self.branch {
            self.scope == Scope::Subfolders
        } else {
            !Query::parse(&self.query, Clock::default()).is_empty()
        }
    }
}

impl Explorer {
    pub(crate) fn capture_search_preset(&self, cx: &App) -> Option<String> {
        let preset = Preset {
            scope: self.scope(),
            query: self.box_query(cx),
            branch: self.branch_view_active(),
        };
        if !preset.valid() {
            return None;
        }
        serde_json::to_string(&preset).ok()
    }

    pub(crate) fn run_search_preset(
        &mut self,
        data: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(preset) = Preset::decode(data).filter(Preset::valid) else {
            return false;
        };
        self.open_preset(preset, window, cx)
    }

    fn open_preset(&mut self, preset: Preset, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if preset.scope != Scope::Computer
            && (self.current_path().is_none() || self.pending.is_some())
        {
            return false;
        }
        // Clear before changing scope: a previous content query must never start a new walk.
        self.reset_filter(cx);
        self.similar.close();
        self.panel.menu = None;
        self.panel.dismissed = false;
        self.panel.cursor = PanelItem::Scope(preset.scope);
        self.set_scope(preset.scope, cx);
        self.search.branch = preset.branch;
        self.write_query(preset.query, None, true, window, cx);
        self.panel.strip_open = false;
        window.focus(&self.list_focus, cx);
        true
    }

    pub(crate) const fn branch_view_active(&self) -> bool {
        self.search.branch
    }

    pub(crate) fn toggle_branch_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.branch_view_active() {
            self.reset_filter(cx);
            window.focus(&self.list_focus, cx);
            return;
        }
        self.open_preset(
            Preset {
                scope: Scope::Subfolders,
                query: String::new(),
                branch: true,
            },
            window,
            cx,
        );
    }

    pub(super) fn branch_label(&self) -> &'static str {
        let truncated = self.search.results.as_ref().is_some_and(|r| r.truncated);
        match (rust_i18n::locale().starts_with("zh"), truncated) {
            (true, false) => "分支视图 · 仅文件",
            (true, true) => "分支视图 · 已截断",
            (false, false) => "Branch · Files only",
            (false, true) => "Branch · Truncated",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_search_presets_match_their_filters() {
        let clock = Clock {
            now: 2 * 86400 + 4500,
            utc_offset: 0,
        };
        let query = |key| {
            let preset = Preset::decode(key).unwrap();
            assert_eq!(preset.scope, Scope::Subfolders);
            assert!(preset.valid());
            Query::parse(&preset.query, clock)
        };
        assert!(query("today").accepts("a", false, 0, clock.now - 3600));
        assert!(!query("today").accepts("a", true, 0, clock.now));
        assert!(query("last30").accepts("a", false, 0, clock.now - 1800));
        assert!(!query("last30").accepts("a", false, 0, clock.now - 1801));
        assert!(query("config").accepts("a.YML", false, 0, 0));
        assert!(query("exe").accepts("a.EXE", false, 0, 0));
        assert!(!query("exe").accepts("a.dll", false, 0, 0));
        assert!(!query("large").accepts("a", false, 1 << 30, 0));
        assert!(query("large").accepts("a", false, (1 << 30) + 1, 0));
        assert!(Preset::decode("unknown").is_none());
    }
}
