//! Cached per-row appearance. No strings are allocated while scrolling.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use arke_core::Entry;
use gpui::{App, Hsla, rgb};
use parking_lot::RwLock;

use crate::settings::{AgePalette, FileColors, PaneTone, Settings};
use crate::theme;

static NUMBERS: AtomicBool = AtomicBool::new(false);
static DIVIDERS: AtomicBool = AtomicBool::new(false);
static COLORS: RwLock<(FileColors, PaneTone, AgePalette)> =
    RwLock::new((FileColors::Off, PaneTone::Copper, AgePalette::GREEN));

pub(super) fn apply(s: &Settings) -> bool {
    let numbers = s.classic() && s.classic_numbers;
    let dividers = s.classic() && s.classic_dividers;
    let mut changed = NUMBERS.swap(numbers, Ordering::Relaxed) != numbers;
    changed |= DIVIDERS.swap(dividers, Ordering::Relaxed) != dividers;
    let mut colors = COLORS.write();
    let next = (s.classic_colors, s.classic_tone, s.classic_age_palette);
    changed |= *colors != next;
    *colors = next;
    changed
}

pub(crate) fn classic_numbers() -> bool {
    NUMBERS.load(Ordering::Relaxed)
}

pub(crate) fn classic_dividers() -> bool {
    DIVIDERS.load(Ordering::Relaxed)
}

fn pane_keys(active: bool, right: bool) -> (&'static str, &'static str) {
    match (active, right) {
        (true, false) => ("left_fg", "left_bg"),
        (true, true) => ("right_fg", "right_bg"),
        (false, false) => ("left_inactive_fg", "left_inactive_bg"),
        (false, true) => ("right_inactive_fg", "right_inactive_bg"),
    }
}

pub(crate) fn classic_pane_ink(active: bool, right: bool) -> gpui::Rgba {
    let style = crate::xy_style::current();
    if style.flag("bar_match_tab", false) && style.flag("tab_colors", false) {
        return style.color("tab_fg").map_or_else(theme::text, rgb);
    }
    if let Some(ink) = style.color(pane_keys(active, right).0) {
        return rgb(ink);
    }

    if COLORS.read().1 == PaneTone::Sides {
        theme::CLASSIC_HIGHLIGHT_INK
    } else {
        theme::text()
    }
}

pub(crate) fn classic_pane_color(active: bool, right: bool) -> Hsla {
    let style = crate::xy_style::current();
    if style.flag("bar_match_tab", false) && style.flag("tab_colors", false) {
        return style
            .color("tab_bg")
            .map_or_else(|| theme::list_paper(true), rgb)
            .into();
    }
    if let Some(fill) = style.color(pane_keys(active, right).1) {
        return rgb(fill).into();
    }
    let (light, dark) = match (active, COLORS.read().1) {
        (false, PaneTone::Sides) if right => (0xb9b4b1, 0x514d49),
        (false, PaneTone::Sides) => (0xb1b6bc, 0x444b52),
        (true, PaneTone::Sides) if right => (0xb68a6f, 0x875f46),
        (true, PaneTone::Sides) => (0x5c97de, 0x38689f),
        (false, _) => (0xe1e2e4, 0x393b3f),
        (true, PaneTone::Copper) => (0xd9b996, 0x654933),
        (true, PaneTone::Blue) => (0xbcdaf8, 0x264e73),
        (true, PaneTone::Green) => (0xbadcc8, 0x24503c),
        (true, PaneTone::Gray) => (0xbfc6ce, 0x4a5260),
    };
    rgb(if theme::is_dark() { dark } else { light }).into()
}

#[derive(Default)]
struct AgeRefresh {
    pending: bool,
}

impl gpui::Global for AgeRefresh {}

#[derive(Clone, Copy)]
struct Today {
    now: SystemTime,
    midnight: SystemTime,
}

impl Today {
    fn new(now: SystemTime, utc_offset: i64) -> Option<Self> {
        let utc = i64::try_from(now.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs()).ok()?;
        let midnight = utc - (utc + utc_offset).rem_euclid(86_400);
        Some(Self {
            now,
            midnight: SystemTime::UNIX_EPOCH + Duration::from_secs(midnight.try_into().ok()?),
        })
    }

    fn bucket(self, modified: Option<SystemTime>) -> Option<usize> {
        let modified = modified?;
        let age = self.now.duration_since(modified).ok()?;
        (modified >= self.midnight).then_some(usize::from(age > Duration::from_secs(30 * 60)))
    }
}

/// One wake-up for all visible lists. Only painting another age-colored list schedules the next.
fn age_clock(cx: &mut App) -> Option<Today> {
    let refresh = cx.default_global::<AgeRefresh>();
    if !refresh.pending {
        refresh.pending = true;
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_secs(60))
                .await;
            cx.update(|cx| {
                cx.default_global::<AgeRefresh>().pending = false;
                if theme::classic() && COLORS.read().0 == FileColors::Modified {
                    super::note_change(cx);
                }
            });
        })
        .detach();
    }
    Today::new(SystemTime::now(), crate::platform::sys::clock().utc_offset)
}

impl AgePalette {
    pub(crate) fn ink(self, bucket: usize) -> u32 {
        let fill = self.0[bucket];
        if fill == Self::GREEN.0[bucket] {
            return [0xffff80, 0xffffff][bucket];
        }
        // Use the higher-contrast foreground for user-defined backgrounds.
        let channel = |value: u32| {
            let s = (value & 255) as f32 / 255.;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        let luminance =
            0.2126 * channel(fill >> 16) + 0.7152 * channel(fill >> 8) + 0.0722 * channel(fill);
        if luminance > 0.179 { 0 } else { 0xffffff }
    }
}

/// Every row in one batch sees the same settings and clock, even across a cutoff.
pub(crate) fn classic_color(
    cx: &mut App,
) -> impl Fn(&Entry, &mut App) -> Option<(Hsla, Option<Hsla>)> + use<> {
    let (mode, _, palette) = *COLORS.read();
    let custom = crate::xy_style::custom_filters();
    let style = crate::xy_style::current();
    let enabled = style.flag("filters_enabled", true) && style.flag("filters_list", true);
    let today = if mode == FileColors::Modified {
        age_clock(cx)
    } else {
        None
    };
    let swatches = [0, 1].map(|i| (rgb(palette.ink(i)).into(), Some(rgb(palette.0[i]).into())));
    let offset = crate::platform::sys::clock().utc_offset;
    move |entry, _cx| {
        if !enabled || mode == FileColors::Off {
            return None;
        }
        if mode == FileColors::Modified
            && (custom
                || entry.size == 0
                || entry.attributes & 0x4c04 != 0
                || entry.is_link()
                || entry.name.len() >= 260)
        {
            let hit = crate::xy_style::filter_color(entry, today?.now, offset);
            if custom || hit.is_some() {
                return hit;
            }
        }
        if let Some(i) = today.and_then(|day| day.bucket(entry.modified)) {
            return Some(swatches[i]);
        }
        type_color(mode, entry.extension(), entry.is_dir_like())
    }
}

fn type_color(mode: FileColors, extension: &str, is_dir: bool) -> Option<(Hsla, Option<Hsla>)> {
    if mode == FileColors::Off {
        return None;
    }
    let matches = |exts: &[&str]| exts.iter().any(|ext| extension.eq_ignore_ascii_case(ext));
    if mode == FileColors::Modified && !is_dir {
        const TYPES: &[(&[&str], u32, u32)] = &[
            (&["exe", "bat"], 0xd24257, 0xffa2a8),
            (&["dll", "ocx"], 0x7800f0, 0xd6aafd),
            (&["zip", "rar"], 0xcc6600, 0xffc580),
            (&["txt", "ini"], 0x38a050, 0x88de9f),
            (&["htm", "html", "php"], 0x4287d2, 0x92cfff),
            (&["png", "jpg", "gif", "bmp"], 0x933968, 0xf4a6cf),
            (&["mp3", "wav"], 0xff8000, 0xffb86b),
        ];
        if let Some(&(_, light, dark)) = TYPES.iter().find(|(exts, ..)| matches(exts)) {
            return Some((
                rgb(if theme::is_dark() { dark } else { light }).into(),
                None,
            ));
        }
    }
    let (light, dark, tint) = if is_dir {
        if mode != FileColors::Highlight {
            return None;
        }
        (0x275309, 0xc3f697, 0x87ce44)
    } else if matches(&["exe", "msi", "bat", "cmd", "com", "ps1"]) {
        (0xa42b36, 0xffa2a8, 0xf86b75)
    } else if matches(&["dll", "pdb", "sys", "lib", "so", "dylib"]) {
        (0x7035a1, 0xd6aafd, 0xb073e6)
    } else if matches(&["zip", "rar", "7z", "tar", "gz", "xz", "bz2", "zst"]) {
        (0x92500c, 0xffc580, 0xecad45)
    } else if matches(&["rs", "js", "ts", "py", "cpp", "c", "h", "cs", "go", "java"]) {
        (0x135a96, 0x92cfff, 0x4498e6)
    } else if matches(&["jpg", "jpeg", "png", "gif", "svg", "webp", "avif", "bmp"]) {
        (0x006751, 0x8ce0bf, 0x41c293)
    } else {
        return None;
    };
    let ink = rgb(if theme::is_dark() { dark } else { light }).into();
    let background = (mode == FileColors::Highlight).then(|| {
        let mut fill = Hsla::from(rgb(tint));
        fill.a = 0.16;
        fill
    });
    Some((ink, background))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_modified_starts_at_local_midnight_and_excludes_the_future() {
        let hour = Duration::from_secs(3600);
        let second = Duration::from_secs(1);
        let utc = SystemTime::UNIX_EPOCH + Duration::from_secs(20_000 * 86_400);
        for offset in [28_800_i64, -18_000, 19_800] {
            let midnight = if offset >= 0 {
                utc - Duration::from_secs(offset.unsigned_abs())
            } else {
                utc + Duration::from_secs(offset.unsigned_abs())
            };
            let day = Today::new(midnight + hour, offset).unwrap();
            assert_eq!(day.bucket(None), None);
            assert_eq!(day.bucket(Some(midnight - second)), None);
            assert_eq!(day.bucket(Some(midnight)), Some(1));
            let boundary = day.now - Duration::from_secs(30 * 60);
            assert_eq!(day.bucket(Some(boundary - second)), Some(1));
            assert_eq!(day.bucket(Some(boundary)), Some(0));
            assert_eq!(day.bucket(Some(boundary + second)), Some(0));
            assert_eq!(day.bucket(Some(day.now)), Some(0));
            assert_eq!(day.bucket(Some(day.now + second)), None);
            let early = Today::new(midnight + second, offset).unwrap();
            assert_eq!(early.bucket(Some(midnight - second)), None);
            assert_eq!(early.bucket(Some(midnight)), Some(0));
        }
    }

    #[test]
    fn classic_age_palette_keeps_xy_inks_and_uses_contrast_for_custom_colors() {
        let green = AgePalette::default();
        assert_eq!(green.0, [0x5c9e1b, 0x74c622]);
        assert_eq!([green.ink(0), green.ink(1)], [0xffff80, 0xffffff]);
        for pair in [
            AgePalette::BLUE,
            AgePalette::PURPLE,
            AgePalette::AMBER,
            AgePalette([0, 0xffffff]),
        ] {
            assert_eq!([pair.ink(0), pair.ink(1)], [0xffffff, 0]);
        }
    }
}
