//! The native editor holds a snapshot, never the live store. Only fields changed since
//! the last Apply cross back; another window may have navigated or changed settings.
use super::Style;
use crate::explorer::{ViewMode, drop_policy::DragDefault, scope::Scope};
use crate::settings::*;
#[cfg(test)]
use std::sync::Arc;

pub(super) const GROUPS: &[(&str, std::ops::Range<usize>)] = &[
    ("general", 6..14),
    ("category", 0..6),
    ("information", 14..18),
    ("operations", 18..20),
    ("finding", 20..22),
    ("preview_group", 22..26),
    ("panes", 26..28),
    ("other", 28..30),
];

pub(super) struct Binding {
    pub(super) key: &'static str,
    get: fn(&Settings) -> String,
    set: fn(&mut Settings, &str),
}
macro_rules! switches {
    ($($field:ident),* $(,)?) => { &[$(Binding {
        key:concat!("cfg_",stringify!($field)),
        get:|s|u8::from(s.$field).to_string(),
        set:|s,v|s.$field=v=="1",
    }),*] };
}
macro_rules! options {
    ($field:ident, $($variant:expr),+) => { Binding {
        key:concat!("cfg_", stringify!($field)),
        get: |s| [$($variant),+].iter().position(|v| *v==s.$field).unwrap_or_default().to_string(),
        set: |s,v| if let Some(value)=v.parse::<usize>().ok().and_then(|ix|[$($variant),+].get(ix).copied()) { s.$field=value; },
    } };
}
const SWITCHES: &[Binding] = switches![
    sidebar_follow,
    sidebar_peek,
    recycle_pinned,
    details_tree,
    folder_sizes,
    show_checkboxes,
    show_hidden,
    hide_dotfiles,
    show_protected,
    show_extensions,
    full_dates,
    classic_numbers,
    classic_dividers,
    classic_menu,
    classic_toolbar,
    classic_hover,
    classic_tab_switch,
    sort_descending,
    group_rows,
    group_folders_own,
    preview_info_hidden,
    video_muted,
    remember_folder_views,
    warn_extension_change,
    show_thumbnails,
    network_thumbnails,
    remember_folders,
    remember_commands,
    home_recent_files,
    search_history,
    expand_more_options,
    single_click,
    point_to_select,
    double_click_up,
    swipe_nav,
    confirm_recycle,
    search_network_auto,
    status_chip,
    single_window,
    tray_icon,
    keep_running,
    autostart,
    update_auto,
    whats_new_auto,
    show_size,
    show_type,
    show_modified,
    show_created,
    show_extension,
    show_attributes,
    show_link_target,
    show_dimensions,
    show_length,
    decimal_sizes,
    kb_sizes,
    fast_copy,
    fast_recycle,
    queue_same_drive,
    verify_copies,
    global_search,
    search_everything,
    search_skip_build_dirs,
    preview_pane,
    one_tab_per_folder,
    double_click_closes_tab,
    open_folders_in_arke,
    win_e_opens_arke,
    this_pc_opens_dirweave,
    plugins_enabled,
    compare_enabled,
];
macro_rules! column_width {
    ($col:ident) => {
        Binding {
            key: concat!("cfg_width_", stringify!($col)),
            get: |s| {
                s.column_widths
                    .get(crate::prefs::Col::$col)
                    .unwrap_or_default()
                    .to_string()
            },
            set: |s, v| {
                s.column_widths
                    .set(crate::prefs::Col::$col, v.parse().ok().filter(|n| *n != 0))
            },
        }
    };
}
const OPTIONS: &[Binding] = &[
    options!(
        group_by,
        None,
        Some(SortBy::Name),
        Some(SortBy::Modified),
        Some(SortBy::Size),
        Some(SortBy::Type),
        Some(SortBy::Created),
        Some(SortBy::Extension),
        Some(SortBy::Attributes),
        Some(SortBy::Dimensions),
        Some(SortBy::Length)
    ),
    Binding {
        key: "cfg_language",
        get: |s| {
            arke_lang::LANGS
                .iter()
                .position(|lang| s.language == Language::Is(lang))
                .map_or(0, |i| i + 1)
                .to_string()
        },
        set: |s, v| {
            s.language = v
                .parse::<usize>()
                .ok()
                .and_then(|i| i.checked_sub(1))
                .and_then(|i| arke_lang::LANGS.get(i))
                .map_or(Language::System, Language::Is);
        },
    },
    Binding {
        key: "cfg_accent",
        get: |s| s.accent.into(),
        set: |s, v| s.accent = Accent::from(v.to_owned()),
    },
    Binding {
        key: "cfg_tint",
        get: |s| s.tint.into(),
        set: |s, v| s.tint = Tint::from(v.to_owned()),
    },
    Binding {
        key: "cfg_background_image",
        get: |s| {
            s.background_image
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        },
        set: |s, v| {
            let path = v.trim().trim_matches('"').trim();
            s.background_image = (!path.is_empty()).then(|| path.into());
        },
    },
    Binding {
        key: "cfg_background_opacity",
        get: |s| s.background_opacity.to_string(),
        set: |s, v| {
            if let Ok(p) = v.parse::<u8>() {
                s.background_opacity = p.min(100);
            }
        },
    },
    Binding {
        key: "cfg_video_volume",
        get: |s| s.video_volume.to_string(),
        set: |s, v| {
            if let Ok(p) = v.parse::<u8>() {
                s.video_volume = p.min(100);
            }
        },
    },
    Binding {
        key: "cfg_icon_size",
        get: |s| s.default_icon_size.pixels().to_string(),
        set: |s, v| {
            if let Ok(px) = v.parse() {
                s.default_icon_size = crate::explorer::IconSize::from_px(px);
            }
        },
    },
    column_width!(Name),
    column_width!(Size),
    column_width!(Type),
    column_width!(Modified),
    column_width!(Created),
    column_width!(Extension),
    column_width!(Attributes),
    column_width!(LinkTarget),
    column_width!(Dimensions),
    column_width!(Length),
    options!(
        default_view,
        ViewMode::Details,
        ViewMode::List,
        ViewMode::Icons,
        ViewMode::Columns,
        ViewMode::Photos
    ),
    options!(
        folders,
        FolderOrder::First,
        FolderOrder::AlwaysFirst,
        FolderOrder::Mixed
    ),
    options!(
        sort_by,
        SortBy::Name,
        SortBy::Modified,
        SortBy::Size,
        SortBy::Type,
        SortBy::Created,
        SortBy::Extension,
        SortBy::Attributes,
        SortBy::Dimensions,
        SortBy::Length
    ),
    options!(nav_scope, NavScope::AcrossTabs, NavScope::WithinTab),
    options!(theme, ThemeMode::System, ThemeMode::Light, ThemeMode::Dark),
    options!(dark_shade, DarkShade::Black, DarkShade::Gray),
    options!(
        density,
        Density::Compact,
        Density::Standard,
        Density::Comfortable
    ),
    options!(ui_scale, 80, 90, 100, 110, 125, 150),
    options!(
        start_location,
        StartLocation::Home,
        StartLocation::LastFolder,
        StartLocation::LastSession,
        StartLocation::HomePage
    ),
    options!(
        copy_path_style,
        CopyPathStyle::Quoted,
        CopyPathStyle::Plain,
        CopyPathStyle::Slash
    ),
    options!(drag_default, DragDefault::Explorer, DragDefault::Copy),
    options!(
        search_default,
        Scope::Here,
        Scope::Subfolders,
        Scope::Computer
    ),
    options!(
        new_tab,
        NewTabAction::GoToFolder,
        NewTabAction::Home,
        NewTabAction::CurrentFolder
    ),
    options!(last_tab, LastTabAction::CloseWindow, LastTabAction::Home),
    options!(
        classic_tone,
        PaneTone::Sides,
        PaneTone::Copper,
        PaneTone::Blue,
        PaneTone::Green,
        PaneTone::Gray
    ),
    options!(tab_layout, TabLayout::Horizontal, TabLayout::Vertical),
    options!(
        tab_strip_place,
        TabStripPlace::OwnRow,
        TabStripPlace::TitleBar
    ),
    options!(
        material,
        Material::Mica,
        Material::MicaAlt,
        Material::Acrylic,
        Material::Solid
    ),
    Binding {
        key: "cfg_layout",
        get: |s| {
            match s.layout_profiles.active {
                LayoutProfile::Classic => "0",
                LayoutProfile::Arke => "1",
                LayoutProfile::Custom => "2",
            }
            .into()
        },
        set: |s, v| {
            s.select_layout_profile(match v {
                "1" => LayoutProfile::Arke,
                "2" => LayoutProfile::Custom,
                _ => LayoutProfile::Classic,
            })
        },
    },
];
fn bindings() -> impl Iterator<Item = &'static Binding> {
    SWITCHES.iter().chain(OPTIONS)
}

pub(super) fn snapshot(s: &Settings) -> Style {
    let mut draft = crate::xy_style::draft(s);
    draft.values.retain(|k, _| !k.starts_with("cfg_"));
    for b in bindings() {
        draft.values.insert(b.key.into(), (b.get)(s));
    }
    draft
}

#[derive(Clone)]
pub(crate) struct Draft {
    pub(super) style: Style,
    pub(super) targets: Vec<String>,
}
impl Draft {
    pub(crate) fn new(s: &Settings, targets: Vec<String>) -> Self {
        let mut style = snapshot(s);
        let first = targets
            .first()
            .map(|p| style.text(p, ""))
            .unwrap_or_default();
        if !first.is_empty() && targets.iter().all(|p| style.text(p, "") == first) {
            style.values.insert("cfg_tag".into(), first.to_owned());
        }
        Self { style, targets }
    }
    pub(crate) fn apply(&self, previous: &Self, s: &mut Settings) {
        let old = &previous.style;
        let new = &self.style;
        let changed = |key: &str| old.values.get(key) != new.values.get(key);
        let mut style = crate::xy_style::draft(s);
        for key in old.values.keys().chain(new.values.keys()) {
            if key.starts_with("cfg_") || !changed(key) {
                continue;
            }
            if let Some(v) = new.values.get(key) {
                style.values.insert(key.clone(), v.clone());
            } else {
                style.values.remove(key);
            }
        }
        if new.rules != old.rules {
            style.rules.clone_from(&new.rules);
        }
        if changed("cfg_tag") {
            let tag = new.text("cfg_tag", "").trim();
            for key in &self.targets {
                if tag.is_empty() {
                    style.values.remove(key);
                } else {
                    style.values.insert(key.clone(), tag.into());
                }
            }
        }
        crate::xy_style::accept(s, style);
        let installed = crate::platform::takeover::integration_available();
        for b in bindings().filter(|b| changed(b.key)) {
            if !installed && installed_only(b.key) {
                continue;
            }
            if let Some(value) = new.values.get(b.key) {
                (b.set)(s, value);
            }
        }
        if changed("cfg_keep_running") && !s.keep_running {
            s.open_folders_in_arke = false;
        } else if installed
            && ((changed("cfg_win_e_opens_arke") && s.win_e_opens_arke)
                || (changed("cfg_this_pc_opens_dirweave") && s.this_pc_opens_dirweave))
        {
            s.open_folders_in_arke = true;
            s.keep_running = true;
        } else if changed("cfg_open_folders_in_arke") && s.open_folders_in_arke {
            s.keep_running = true;
        }
        if !s.open_folders_in_arke {
            s.win_e_opens_arke = false;
            s.this_pc_opens_dirweave = false;
        }
    }
}

pub(super) fn installed_only(key: &str) -> bool {
    matches!(
        key,
        "cfg_autostart"
            | "cfg_open_folders_in_arke"
            | "cfg_win_e_opens_arke"
            | "cfg_this_pc_opens_dirweave"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_tags_widths_and_snapped_thumbnails_survive_apply() {
        let mut s = Settings::fresh_profile();
        let key = crate::xy_style::tag_key(std::path::Path::new(r"C:\local\Manual.txt")).unwrap();
        let old = Draft::new(&s, vec![key.clone()]);
        let mut next = old.clone();
        for (k, v) in [
            ("cfg_tag", "private-test-tag"),
            ("cfg_width_Name", "310"),
            ("cfg_width_Extension", "70"),
            ("cfg_icon_size", "117"),
        ] {
            next.style.values.insert(k.into(), v.into());
        }
        next.apply(&old, &mut s);
        assert_eq!(s.column_widths.name, Some(310));
        assert_eq!(s.column_widths.get(crate::prefs::Col::Extension), Some(70));
        assert_eq!(s.default_icon_size.pixels(), 116);
        assert_eq!(s.xy_style.text(&key, ""), "private-test-tag");
        let exported = export_json(&s).unwrap();
        assert!(!String::from_utf8_lossy(&exported).contains("private-test-tag"));
        let mut backup = parse_export(&exported).unwrap();
        Arc::make_mut(&mut backup.xy_style)
            .values
            .insert(key.clone(), "not-local".into());
        assert_eq!(
            s.imported(backup).xy_style.text(&key, ""),
            "private-test-tag"
        );
        let mut clear = next.clone();
        clear
            .style
            .values
            .insert("cfg_width_Name".into(), "0".into());
        clear.style.values.remove("cfg_tag");
        clear.apply(&next, &mut s);
        assert_eq!(s.column_widths.name, None);
        assert!(!s.xy_style.values.contains_key(&key));
    }

    #[test]
    fn only_changed_fields_apply_and_bridge_keys_stay_out_of_style() {
        let mut s = Settings::fresh_profile();
        let old = Draft::new(&s, vec![]);
        let mut next = old.clone();
        next.style.values.insert("cfg_sort_by".into(), "2".into());
        next.style
            .values
            .insert("cfg_classic_toolbar".into(), "0".into());
        next.style
            .values
            .insert("hover_delay_ms".into(), "240".into());
        s.show_hidden = !s.show_hidden;
        let concurrent = s.show_hidden;
        next.apply(&old, &mut s);
        assert_eq!(s.show_hidden, concurrent);
        assert_eq!(s.sort_by, SortBy::Size);
        assert!(!s.classic_toolbar);
        assert_eq!(s.xy_style.number("hover_delay_ms", 0), 240);
        assert!(!s.xy_style.values.keys().any(|k| k.starts_with("cfg_")));
        let mut changed = s.clone();
        changed.classic_toolbar = true;
        next.apply(&next, &mut changed);
        assert!(changed.classic_toolbar);
    }
}
