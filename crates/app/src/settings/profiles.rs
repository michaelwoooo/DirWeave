//! Only inactive profiles need snapshots. The active one lives in Settings, so edits from the
//! toolbar, another window or an older build are picked up without a second write path.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{
    Accent, ColumnViewWidths, ColumnWidths, DarkShade, Density, IconSize, LastTabAction, Material,
    NavScope, NewTabAction, Settings, SidebarSection, SortBy, TabLayout, TabStripPlace, ThemeMode,
    Tint, ViewMode,
};
use crate::layout::Item;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LayoutProfile {
    #[default]
    Arke,
    Classic,
    Custom,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "serde_json::Value")]
pub(crate) struct LayoutProfiles {
    pub(crate) active: LayoutProfile,
    // Settings is cloned by the views and on every settings edit, including during a drag.
    saved: BTreeMap<LayoutProfile, Arc<Values>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FileColors {
    Off,
    Types,
    Highlight,
    #[default]
    Modified,
}

/// Background pair in order: the last 30 minutes, then earlier today.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "[String; 2]", into = "[String; 2]")]
pub(crate) struct AgePalette(pub(crate) [u32; 2]);

impl AgePalette {
    pub(crate) const GREEN: Self = Self([0x5c9e1b, 0x74c622]);
    pub(crate) const BLUE: Self = Self([0x185b9e, 0x91ceff]);
    pub(crate) const PURPLE: Self = Self([0x663a99, 0xd6b5ff]);
    pub(crate) const AMBER: Self = Self([0x954500, 0xffce72]);
}

impl Default for AgePalette {
    fn default() -> Self {
        Self::GREEN
    }
}

impl From<[String; 2]> for AgePalette {
    fn from(codes: [String; 2]) -> Self {
        let mut pair = Self::default();
        for (slot, code) in pair.0.iter_mut().zip(codes) {
            if let Some(color) = Accent::parse_hex(&code) {
                *slot = color;
            }
        }
        pair
    }
}

impl From<AgePalette> for [String; 2] {
    fn from(pair: AgePalette) -> Self {
        pair.0.map(Accent::hex)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PaneTone {
    #[default]
    Sides,
    Copper,
    Blue,
    Green,
    Gray,
}

impl LayoutProfiles {
    pub(super) fn is_unused(&self) -> bool {
        self.active == LayoutProfile::Arke && self.saved.is_empty()
    }
}

impl From<serde_json::Value> for LayoutProfiles {
    fn from(mut raw: serde_json::Value) -> Self {
        let mut profiles = Self::default();
        let Some(fields) = raw.as_object_mut() else {
            return profiles;
        };
        if let Some(active) = fields.remove("active") {
            profiles.active = serde_json::from_value(active).unwrap_or_default();
        }
        // Ignore an unknown or malformed slot in isolation. Never log the snapshot (paths).
        if let Some(serde_json::Value::Object(saved)) = fields.remove("saved") {
            for (name, value) in saved {
                if let Ok(id) = LayoutProfile::deserialize(serde_json::Value::String(name))
                    && id != profiles.active
                    && value.is_object()
                    && let Ok(values) = serde_json::from_value(value)
                {
                    profiles.saved.insert(id, values);
                }
            }
        }
        profiles
    }
}

// A single allowlist keeps capture and restore symmetric. In particular, never snapshot the
// session, favorites, shell integration, permissions or file operation defaults.
macro_rules! profile_values {
    ($($field:ident: $ty:ty,)+) => {
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(default)]
        struct Values {
            $($field: $ty,)+
        }

        impl Default for Values {
            fn default() -> Self {
                Self::capture(&Settings::default())
            }
        }

        impl Values {
            fn capture(s: &Settings) -> Self {
                Self { $($field: s.$field.to_owned(),)+ }
            }

            fn apply(self, s: &mut Settings) {
                $(s.$field = self.$field;)+
            }
        }
    };
}

profile_values! {
    classic_chrome: bool,
    classic_menu: bool,
    classic_toolbar: bool,
    classic_numbers: bool,
    classic_dividers: bool,
    classic_hover: bool,
    classic_tab_switch: bool,
    classic_colors: FileColors,
    classic_age_palette: AgePalette,
    classic_tone: PaneTone,
    theme: ThemeMode,
    dark_shade: DarkShade,
    accent: Accent,
    tint: Tint,
    material: Material,
    font: String,
    background_image: Option<PathBuf>,
    background_opacity: u8,
    ui_scale: u32,
    density: Density,

    tab_layout: TabLayout,
    tab_strip_place: TabStripPlace,
    sidebar_collapsed: bool,
    sidebar_peek: bool,
    sidebar_width: f32,
    sidebar_split: f32,
    collapsed_sections: Vec<SidebarSection>,
    hidden_sections: Vec<SidebarSection>,
    hidden_places: Vec<PathBuf>,
    recycle_pinned: bool,
    sidebar_order: Vec<String>,
    pane_bar_order: Vec<String>,
    pane_bar_hidden: Vec<String>,
    classic_control_panel: bool,
    nav_hidden: Vec<String>,
    nav_sidebar_top: Vec<String>,
    nav_pane_bar: Vec<String>,
    preview_pane: bool,
    preview_width: Option<u16>,
    preview_split: Option<u16>,
    preview_info_hidden: bool,
    default_view: ViewMode,
    default_icon_size: IconSize,
    column_view_widths: ColumnViewWidths,
    group_rows: bool,
    group_by: Option<SortBy>,
    group_folders_own: bool,
    details_tree: bool,
    show_checkboxes: bool,
    status_chip: bool,
    full_dates: bool,
    column_widths: ColumnWidths,
    column_order: Vec<String>,
    show_modified: bool,
    show_created: bool,
    show_type: bool,
    show_size: bool,
    show_extension: bool,
    show_attributes: bool,
    show_link_target: bool,
    show_dimensions: bool,
    show_length: bool,

    sidebar_follow: bool,
    nav_scope: NavScope,
    swipe_nav: bool,
    one_tab_per_folder: bool,
    double_click_closes_tab: bool,
    new_tab: NewTabAction,
    last_tab: LastTabAction,
    double_click_up: bool,
    single_click: bool,
    point_to_select: bool,
    shortcuts: BTreeMap<String, Vec<String>>,
}

impl Values {
    fn classic(s: &Settings) -> Self {
        let keys = |items: &[Item]| items.iter().map(|item| item.key().to_owned()).collect();
        Self {
            // Keep the user's light/dark preference, text size and custom shortcut bindings.
            classic_chrome: true,
            material: Material::Solid,
            tint: Tint::Paper,
            accent: Accent::Windows,
            background_image: None,
            density: Density::Compact,
            tab_layout: TabLayout::Horizontal,
            tab_strip_place: TabStripPlace::OwnRow,
            sidebar_collapsed: false,
            sidebar_follow: true,
            collapsed_sections: vec![SidebarSection::Favorites, SidebarSection::Network],
            hidden_sections: vec![SidebarSection::Shelf],
            sidebar_order: keys(&[
                Item::ThisPc,
                Item::Favorites,
                Item::Home,
                Item::Network,
                Item::RecycleBin,
                Item::Shelf,
                Item::Tabs,
            ]),
            nav_sidebar_top: vec![Item::EditLayout.key().to_owned()],
            nav_pane_bar: keys(&[Item::Back, Item::Forward, Item::Refresh]),
            nav_hidden: Vec::new(),
            pane_bar_order: keys(&[
                Item::NewFolder,
                Item::Cut,
                Item::Copy,
                Item::Paste,
                Item::Rename,
                Item::Delete,
                Item::Open,
                Item::Peer,
            ]),
            pane_bar_hidden: keys(&[Item::Open]),
            show_extension: true,
            show_size: true,
            show_type: true,
            show_modified: true,
            show_created: true,
            column_order: ["extension", "size", "type", "modified", "created"]
                .map(str::to_owned)
                .to_vec(),
            default_view: ViewMode::Details,
            group_rows: false,
            details_tree: false,
            preview_pane: false,
            show_checkboxes: false,
            status_chip: true,
            full_dates: true,
            single_click: false,
            double_click_up: true,
            one_tab_per_folder: false,
            new_tab: NewTabAction::CurrentFolder,
            nav_scope: NavScope::WithinTab,
            ..Self::capture(s)
        }
    }
}

impl Settings {
    /// A new installation starts in Classic. The deserialization baseline must stay
    /// native so old settings and saved native profiles keep their original layout.
    pub(crate) fn fresh_profile() -> Self {
        let mut settings = Self::default();
        settings.select_layout_profile(LayoutProfile::Classic);
        settings
    }

    pub(crate) fn classic(&self) -> bool {
        match self.layout_profiles.active {
            LayoutProfile::Arke => false,
            LayoutProfile::Classic => true,
            LayoutProfile::Custom => self.classic_chrome,
        }
    }

    pub(crate) fn select_layout_profile(&mut self, next: LayoutProfile) {
        let current = self.layout_profiles.active;
        if current == next {
            return;
        }
        self.classic_chrome = self.classic();
        let previous = Arc::new(Values::capture(self));
        let values = self.layout_profiles.saved.remove(&next);
        self.layout_profiles.saved.insert(current, previous);
        self.layout_profiles.active = next;
        if let Some(values) = values {
            Arc::unwrap_or_clone(values).apply(self);
        } else {
            match next {
                LayoutProfile::Arke => Values::default().apply(self),
                LayoutProfile::Classic => Values::classic(self).apply(self),
                // The first switch to Custom starts with a copy of the current profile.
                LayoutProfile::Custom => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{self, Region};
    use crate::settings::{NavPlace, export_json, parse_export};

    #[test]
    fn classic_age_palette_round_trips_and_preserves_existing_choices() {
        let mut s: Settings = serde_json::from_str(r#"{"classic_colors":"off"}"#).unwrap();
        assert_eq!(s.classic_colors, FileColors::Off);
        assert_eq!(s.classic_age_palette, AgePalette::GREEN);
        s.select_layout_profile(LayoutProfile::Classic);
        assert_eq!(s.classic_colors, FileColors::Off);
        let custom = AgePalette([0x123456, 0xabcdef]);
        s.classic_age_palette = custom;
        s.select_layout_profile(LayoutProfile::Arke);
        assert_eq!(s.classic_age_palette, AgePalette::GREEN);
        let mut restored: Settings =
            serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        restored.select_layout_profile(LayoutProfile::Classic);
        assert_eq!(restored.classic_age_palette, custom);
        assert_eq!(restored.classic_colors, FileColors::Off);
        assert_eq!(
            Settings::fresh_profile().classic_colors,
            FileColors::Modified
        );
        let malformed: Settings =
            serde_json::from_str(r##"{"classic_age_palette":["oops","#112233"]}"##).unwrap();
        assert_eq!(malformed.classic_age_palette.0, [0x5c9e1b, 0x112233]);
    }

    #[test]
    fn old_settings_are_the_arke_profile_until_a_switch() {
        let mut s: Settings = serde_json::from_str(
            r#"{"density":"comfortable","double_click_up":true,"newer_setting":42}"#,
        )
        .unwrap();
        assert_eq!(s.layout_profiles.active, LayoutProfile::Arke);
        assert_eq!(s.density, Density::Comfortable);
        let old = s.clone();
        s.select_layout_profile(LayoutProfile::Arke);
        assert_eq!(s, old);
        assert!(
            serde_json::to_value(s)
                .unwrap()
                .get("layout_profiles")
                .is_none()
        );
    }

    #[test]
    fn classic_is_compact_with_a_following_tree_and_per_tab_navigation() {
        let mut s = Settings {
            theme: ThemeMode::Dark,
            sidebar_collapsed: true,
            hidden_sections: vec![SidebarSection::ThisPc],
            single_click: true,
            ..Settings::default()
        };
        s.select_layout_profile(LayoutProfile::Classic);
        assert_eq!(s.theme, ThemeMode::Dark);
        assert_eq!(s.tab_layout, TabLayout::Horizontal);
        assert_eq!(s.tab_strip_place, TabStripPlace::OwnRow);
        assert_eq!(s.density, Density::Compact);
        assert!(s.sidebar_follow && !s.sidebar_collapsed);
        assert_eq!(layout::order(Region::Sidebar, &s)[0], Item::ThisPc);
        assert!(!s.is_hidden(SidebarSection::ThisPc));
        assert!(!s.is_collapsed(SidebarSection::ThisPc));
        assert_eq!(
            layout::nav_at(NavPlace::PaneBar, &s),
            [Item::Back, Item::Forward, Item::Refresh]
        );
        assert_eq!(s.nav_scope, NavScope::WithinTab);
        assert_eq!(s.new_tab, NewTabAction::CurrentFolder);
        assert!(s.double_click_up && !s.single_click && !s.one_tab_per_folder);
    }

    #[test]
    fn edits_are_independent_after_switching_saving_and_importing() {
        let mut s = Settings {
            material: Material::Acrylic,
            font: "My Font".to_owned(),
            sidebar_width: 291.,
            background_image: Some(PathBuf::from("paper.jpg")),
            pane_bar_hidden: vec!["cut".to_owned()],
            ..Settings::default()
        };
        let arke = Values::capture(&s);
        s.select_layout_profile(LayoutProfile::Classic);
        assert!(s.classic_hover);
        s.classic_hover = false;
        s.density = Density::Standard;
        s.shortcuts
            .insert("go_up".to_owned(), vec!["ctrl-_".to_owned()]);
        let classic = Values::capture(&s);
        s.select_layout_profile(LayoutProfile::Custom);
        assert_eq!(Values::capture(&s), classic);
        s.accent = Accent::Color(0x00_78_d4);
        s.default_view = ViewMode::Icons;
        s.default_icon_size = IconSize::LARGE;
        s.pane_bar_hidden.clear();
        s.double_click_up = false;
        let custom = Values::capture(&s);
        s.select_layout_profile(LayoutProfile::Custom);
        assert_eq!(Values::capture(&s), custom);
        let mut s: Settings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(s.layout_profiles.active, LayoutProfile::Custom);
        s.select_layout_profile(LayoutProfile::Arke);
        assert_eq!(Values::capture(&s), arke);
        let mut s = parse_export(&export_json(&s).unwrap()).unwrap();
        for (id, expected) in [
            (LayoutProfile::Classic, classic),
            (LayoutProfile::Custom, custom),
            (LayoutProfile::Arke, arke),
        ] {
            s.select_layout_profile(id);
            assert_eq!(Values::capture(&s), expected);
            assert!(!s.layout_profiles.saved.contains_key(&id));
        }
    }

    #[test]
    fn switching_never_rolls_back_user_data_or_file_operation_preferences() {
        let mut s = Settings::default();
        s.select_layout_profile(LayoutProfile::Classic);
        s.confirm_recycle = true;
        s.recent.push(PathBuf::from("recent"));
        s.pinned.push(PathBuf::from("pinned"));
        s.session
            .tabs
            .push(serde_json::from_str(r#"{"panes":["work"]}"#).unwrap());
        s.select_layout_profile(LayoutProfile::Arke);
        assert!(s.confirm_recycle);
        assert_eq!(s.recent, [PathBuf::from("recent")]);
        assert_eq!(s.pinned, [PathBuf::from("pinned")]);
        assert_eq!(s.session.tabs.len(), 1);
    }

    #[test]
    fn bad_slot_does_not_reset_the_other_profiles_or_the_live_settings() {
        let mut s: Settings = serde_json::from_value(serde_json::json!({
            "font": "keep",
            "layout_profiles": {
                "active": "classic",
                "saved": {
                    "future": {},
                    "custom": {"density": "unknown"},
                    "arke": {"font": "old"}
                }
            }
        }))
        .unwrap();
        assert_eq!(s.font, "keep");
        assert_eq!(s.layout_profiles.saved.len(), 1);
        s.select_layout_profile(LayoutProfile::Arke);
        assert_eq!(s.font, "old");
        s.select_layout_profile(LayoutProfile::Classic);
        assert_eq!(s.font, "keep");
    }
}
