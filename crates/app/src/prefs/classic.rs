//! Cached per-row appearance. No strings are allocated while scrolling.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use arke_core::Entry;
use gpui::{App, Hsla, rgb};
use parking_lot::RwLock;

use crate::settings::{FileColors, PaneTone, Settings};
use crate::theme;

static NUMBERS: AtomicBool = AtomicBool::new(false);
static DIVIDERS: AtomicBool = AtomicBool::new(false);
static COLORS: RwLock<(FileColors, PaneTone)> = RwLock::new((FileColors::Off, PaneTone::Copper));

pub(super) fn apply(s: &Settings) -> bool {
    let numbers = s.classic() && s.classic_numbers;
    let dividers = s.classic() && s.classic_dividers;
    let mut changed = NUMBERS.swap(numbers, Ordering::Relaxed) != numbers;
    changed |= DIVIDERS.swap(dividers, Ordering::Relaxed) != dividers;
    let mut colors = COLORS.write();
    let next = (s.classic_colors, s.classic_tone);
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

pub(crate) fn classic_pane_ink() -> gpui::Rgba {
    if COLORS.read().1 == PaneTone::Sides {
        theme::CLASSIC_HIGHLIGHT_INK
    } else {
        theme::text()
    }
}

pub(crate) fn classic_pane_color(active: bool, right: bool) -> Hsla {
    let (light, dark) = match (active, COLORS.read().1) {
        (false, PaneTone::Sides) if right => (0xb9b5b2, 0x514d49),
        (false, PaneTone::Sides) => (0xb1b7bc, 0x444b52),
        (true, PaneTone::Sides) if right => (0xae8162, 0x875f46),
        (true, PaneTone::Sides) => (0x5d98df, 0x38689f),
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

    fn background(self, modified: Option<SystemTime>) -> Option<u32> {
        let modified = modified?;
        let age = self.now.duration_since(modified).ok()?;
        (modified >= self.midnight).then_some(if age < Duration::from_secs(3600) {
            0x5c9e1b
        } else {
            0x74c622
        })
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

/// Every row in one batch sees the same settings and clock, even across a cutoff.
pub(crate) fn classic_color(
    cx: &mut App,
) -> impl Fn(&Entry) -> Option<(Hsla, Option<Hsla>)> + use<> {
    let mode = COLORS.read().0;
    let today = if mode == FileColors::Modified {
        age_clock(cx)
    } else {
        None
    };
    move |entry| {
        if let Some(tint) = today.and_then(|day| day.background(entry.modified)) {
            return Some((theme::CLASSIC_HIGHLIGHT_INK.into(), Some(rgb(tint).into())));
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
            assert_eq!(day.background(None), None);
            assert_eq!(day.background(Some(midnight - second)), None);
            assert_eq!(day.background(Some(midnight)), Some(0x74c622));
            assert_eq!(day.background(Some(midnight + second)), Some(0x5c9e1b));
            assert_eq!(day.background(Some(day.now)), Some(0x5c9e1b));
            assert_eq!(day.background(Some(day.now + second)), None);
            let early = Today::new(midnight + second, offset).unwrap();
            assert_eq!(early.background(Some(midnight - second)), None);
        }
    }
}
