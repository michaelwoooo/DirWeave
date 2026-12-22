//! Plugin API v1. A manifest describes a contract; it never supplies an executable,
//! working directory, shell snippet or arbitrary command line. Only an explicit user
//! action may start a comparison. Index backends are trusted in-process adapters.
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use arke_core::index::{BuildRules, IndexHit};
use arke_core::index_query::Query;
use rust_i18n::t;
use serde::{Deserialize, Serialize};

use crate::settings::Settings;

pub(crate) const API: u8 = 1;
pub(crate) const AUTO: &str = "auto";
const LIMIT: usize = 32;
const MAX_BYTES: u64 = 16 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Capability {
    Compare,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Targets {
    Files,
    Folders,
    Both,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Protocol {
    Paths,
    DirweaveV1,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    api: u8,
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) version: String,
    capability: Capability,
    targets: Targets,
    protocol: Protocol,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Catalog {
    pub(crate) selected: String,
    pub(crate) installed: Vec<Manifest>,
    pub(crate) bindings: BTreeMap<String, PathBuf>,
}

impl Default for Catalog {
    fn default() -> Self {
        Self {
            selected: AUTO.into(),
            installed: Vec::new(),
            bindings: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Problem {
    Manifest,
    Duplicate,
    Limit,
    Disabled,
    Program,
    Unsupported,
    Selection,
    Pair,
    Missing,
    Same,
    Launch,
}

pub(crate) const BEYOND: &str = "dirweave.beyond-compare";
pub(crate) const WINMERGE: &str = "dirweave.winmerge";
const PROGRAMS: &[(&str, &str, &[&str])] = &[
    (
        BEYOND,
        "Beyond Compare",
        &[
            r"Beyond Compare 5\BCompare.exe",
            r"Beyond Compare 4\BCompare.exe",
        ],
    ),
    (WINMERGE, "WinMerge", &[r"WinMerge\WinMergeU.exe"]),
];

impl Problem {
    pub(crate) fn message(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Manifest => t!("plugins.invalid"),
            Self::Duplicate => t!("plugins.duplicate"),
            Self::Limit => t!("plugins.limit"),
            Self::Disabled => t!("plugins.disabled"),
            Self::Program => t!("plugins.no_program"),
            Self::Unsupported => t!("plugins.unsupported"),
            Self::Selection => t!("plugins.selection"),
            Self::Pair => t!("plugins.pair"),
            Self::Missing => t!("plugins.missing"),
            Self::Same => t!("plugins.same"),
            Self::Launch => t!("plugins.launch"),
        }
    }
}

impl Manifest {
    fn valid(&self) -> bool {
        self.api == API
            && self.id.len() <= 64
            && self.id.contains('.')
            && !self.id.starts_with("dirweave.")
            && self.id.split('.').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            })
            && !self.name.trim().is_empty()
            && self.name.chars().count() <= 48
            && !self.name.chars().any(|c| {
                c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
            && !self.version.is_empty()
            && self.version.len() <= 24
            && self
                .version
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-+".contains(&c))
    }
    fn parse(data: &[u8]) -> Result<Self, Problem> {
        if data.len() > MAX_BYTES as usize {
            return Err(Problem::Manifest);
        }
        let m: Self = serde_json::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data))
            .map_err(|_| Problem::Manifest)?;
        m.valid().then_some(m).ok_or(Problem::Manifest)
    }
    pub(crate) fn read(path: &Path) -> Result<Self, Problem> {
        if !path
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("json"))
            || !path.is_file()
        {
            return Err(Problem::Manifest);
        }
        let mut data = Vec::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut data))
            .map_err(|_| Problem::Manifest)?;
        Self::parse(&data)
    }
    pub(crate) fn target_key(&self) -> &'static str {
        match self.targets {
            Targets::Files => "plugins.files",
            Targets::Folders => "plugins.folders",
            Targets::Both => "plugins.both",
        }
    }
}

impl Catalog {
    pub(crate) fn choices(&self) -> Vec<(String, String)> {
        let mut rows: Vec<_> = PROGRAMS
            .iter()
            .map(|(id, name, _)| ((*id).to_owned(), (*name).to_owned()))
            .collect();
        rows.extend(
            self.installed
                .iter()
                .filter(|m| m.valid())
                .take(LIMIT)
                .map(|m| (m.id.clone(), format!("{} · {}", m.name, m.version))),
        );
        rows
    }
    pub(crate) fn custom(&self) -> Option<&Manifest> {
        self.installed
            .iter()
            .find(|m| m.id == self.selected && m.valid())
    }
    pub(crate) fn install(&mut self, m: Manifest) -> Result<(), Problem> {
        if !m.valid() {
            return Err(Problem::Manifest);
        }
        if self.installed.len() >= LIMIT {
            return Err(Problem::Limit);
        }
        if self.installed.iter().any(|other| other.id == m.id) {
            return Err(Problem::Duplicate);
        }
        self.bindings.remove(&m.id);
        self.selected.clone_from(&m.id);
        self.installed.push(m);
        Ok(())
    }
    pub(crate) fn remove(&mut self) {
        if self.custom().is_some() {
            self.bindings.remove(&self.selected);
            self.installed.retain(|m| m.id != self.selected);
            self.selected = AUTO.into();
        }
    }
    pub(crate) fn bind(&mut self, id: &str, path: PathBuf) -> Result<(), Problem> {
        if self.selected != id || !self.choices().iter().any(|(k, _)| k == id) || !local_exe(&path)
        {
            return Err(Problem::Program);
        }
        self.bindings.insert(id.into(), path);
        Ok(())
    }
    pub(crate) fn locate(&self) -> Option<PathBuf> {
        let folders = self.custom().is_some_and(|m| m.targets == Targets::Folders);
        self.resolve(folders).ok().map(|(path, _)| path)
    }
    fn resolve(&self, folders: bool) -> Result<(PathBuf, Protocol), Problem> {
        if let Some(m) = self.custom() {
            if matches!(
                (m.targets, folders),
                (Targets::Files, true) | (Targets::Folders, false)
            ) {
                return Err(Problem::Unsupported);
            }
            return self
                .bindings
                .get(&m.id)
                .filter(|p| local_exe(p) && p.is_file())
                .map(|p| (p.clone(), m.protocol))
                .ok_or(Problem::Program);
        }
        for &(id, _, candidates) in PROGRAMS {
            if self.selected != AUTO && self.selected != id {
                continue;
            }
            if let Some(path) = self.bindings.get(id) {
                if local_exe(path) && path.is_file() {
                    return Ok((path.clone(), Protocol::Paths));
                }
                continue;
            }
            for name in candidates {
                for dir in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
                    if let Some(base) = std::env::var_os(dir) {
                        let path = PathBuf::from(base).join(name);
                        if local_exe(&path) && path.is_file() {
                            return Ok((path, Protocol::Paths));
                        }
                    }
                }
            }
        }
        Err(Problem::Program)
    }
}

pub(crate) fn local_exe(path: &Path) -> bool {
    let Some(s) = path.to_str() else {
        return false;
    };
    matches!(s.as_bytes(),[drive,b':',b'\\',..] if drive.is_ascii_alphabetic())
        && path.is_absolute()
        && path
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("exe"))
        && s[3..].split('\\').all(|part| {
            !matches!(part, "" | "." | "..")
                && !part.contains([':', '/', '"', '\0'])
                && !part.ends_with([' ', '.'])
        })
}

fn arguments(protocol: Protocol, folders: bool, paths: [&Path; 2]) -> Vec<OsString> {
    let mut args = Vec::with_capacity(4);
    if protocol == Protocol::DirweaveV1 {
        args.push("--dirweave-compare-v1".into());
        args.push(if folders { "folders" } else { "files" }.into());
    }
    args.extend(paths.map(|p| p.as_os_str().to_owned()));
    args
}

pub(crate) fn compare(
    catalog: &Catalog,
    paths: [PathBuf; 2],
    shell: &dyn crate::shell::Shell,
) -> Result<(), Problem> {
    let [left, right] = &paths;
    let kind = |p: &Path| {
        if !p.is_absolute() || arke_core::site::off_disk(p) {
            return Err(Problem::Unsupported);
        }
        let meta = p.metadata().map_err(|_| Problem::Missing)?;
        if !meta.is_file() && !meta.is_dir() {
            return Err(Problem::Unsupported);
        }
        Ok(meta.is_dir())
    };
    let folders = kind(left)?;
    if kind(right)? != folders {
        return Err(Problem::Pair);
    }
    if arke_core::path::same(left, right) {
        return Err(Problem::Same);
    }
    let (exe, protocol) = catalog.resolve(folders)?;
    if !shell.is_local_disk(&exe) {
        return Err(Problem::Program);
    }
    // Do not search PATH or inherit a folder being compared as the tool's working directory.
    let mut command = Command::new(&exe);
    command
        .current_dir(exe.parent().ok_or(Problem::Program)?)
        .args(arguments(protocol, folders, [left, right]));
    let mut child = command.spawn().map_err(|_| Problem::Launch)?;
    #[cfg(not(windows))]
    let _ = child.wait();
    #[cfg(windows)]
    if child
        .try_wait()
        .map_err(|_| Problem::Launch)?
        .is_some_and(|s| !s.success())
    {
        return Err(Problem::Launch);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum IndexPlugin {
    Everything,
}

pub(crate) trait IndexSource: Send + Sync {
    fn name(&self) -> &'static str;
    fn roots(&self) -> &[PathBuf];
    fn count(&self) -> usize;
    fn search(
        &self,
        query: &Query,
        hits: Vec<IndexHit>,
        limit: usize,
        hidden: bool,
        cancel: &AtomicBool,
    ) -> Option<Vec<IndexHit>>;
}

impl IndexPlugin {
    pub(crate) fn selected(s: &Settings) -> Option<Self> {
        (cfg!(all(windows, feature = "standalone")) && s.plugins_enabled && s.search_everything)
            .then_some(Self::Everything)
    }
    pub(crate) fn connect(
        self,
        roots: &[PathBuf],
        rules: BuildRules,
    ) -> Option<Box<dyn IndexSource>> {
        #[cfg(windows)]
        match self {
            Self::Everything => Some(Box::new(crate::platform::everything::Source::detect(
                roots, rules,
            )?)),
        }
        #[cfg(not(windows))]
        {
            let _ = (roots, rules);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const EXAMPLE: &str = include_str!("../../../docs/plugins/example.json");

    #[test]
    fn strict_manifest_accepts_bom_but_no_launch_settings() {
        let data = format!("\u{feff}{EXAMPLE}");
        let m = Manifest::parse(data.as_bytes()).unwrap();
        assert_eq!(m.protocol, Protocol::DirweaveV1);
        for (k, v) in [
            ("api", serde_json::json!(2)),
            ("id", "dirweave.fake".into()),
            ("id", "org..test".into()),
            ("name", "bad\u{202e}".into()),
            ("version", "".into()),
            ("protocol", "cmd".into()),
            ("targets", "any".into()),
            ("capability", "index".into()),
            ("exe", "program.exe".into()),
            ("args", "{left}".into()),
        ] {
            let mut value = serde_json::to_value(&m).unwrap();
            value[k] = v;
            assert_eq!(
                Manifest::parse(&serde_json::to_vec(&value).unwrap()),
                Err(Problem::Manifest),
                "{k}"
            );
        }
        let padded = format!("{EXAMPLE}{}", " ".repeat(MAX_BYTES as usize));
        assert_eq!(Manifest::parse(padded.as_bytes()), Err(Problem::Manifest));
    }
    #[test]
    fn install_is_bounded_and_never_inherits_a_program() {
        let mut c = Catalog::default();
        let mut m = Manifest::parse(EXAMPLE.as_bytes()).unwrap();
        m.targets = Targets::Files;
        c.bindings.insert(m.id.clone(), "previous.exe".into());
        c.install(m.clone()).unwrap();
        assert!(c.bindings.is_empty());
        assert_eq!(c.resolve(true), Err(Problem::Unsupported));
        assert_eq!(c.resolve(false), Err(Problem::Program));
        assert_eq!(c.install(m.clone()), Err(Problem::Duplicate));
        assert_eq!(
            c.bind(WINMERGE, r"C:\tool.exe".into()),
            Err(Problem::Program)
        );
        c.remove();
        assert_eq!(c, Catalog::default());
        for i in 0..LIMIT {
            m.id = format!("org.test{i}");
            c.install(m.clone()).unwrap();
        }
        m.id = "org.extra".into();
        assert_eq!(c.install(m), Err(Problem::Limit));
    }
    #[cfg(windows)]
    #[test]
    fn binding_and_backup_are_local() {
        let mut s: Settings = serde_json::from_str(r#"{"search_everything":false}"#).unwrap();
        assert!(s.plugins_enabled && s.compare_enabled && !s.search_everything);
        assert_eq!(IndexPlugin::selected(&s), None);
        let c = std::sync::Arc::make_mut(&mut s.plugins);
        let m = Manifest::parse(EXAMPLE.as_bytes()).unwrap();
        c.install(m.clone()).unwrap();
        for value in [
            r"a.exe",
            r"C:tool.exe",
            r"\\share\disk\x.exe",
            r"C:\x.bat",
            r"C:\x.exe:other.exe",
            r"C:\..\x.exe",
            r"C:\a.exe -c",
        ] {
            assert_eq!(c.bind(&m.id, value.into()), Err(Problem::Program));
        }
        c.bind(&m.id, r"C:\Tool A\test.EXE".into()).unwrap();
        let bytes = crate::settings::export_json(&s).unwrap();
        let export = crate::settings::parse_export(&bytes).unwrap();
        assert_eq!(*export.plugins, Catalog::default());
        let mut local = Settings {
            plugins_enabled: false,
            compare_enabled: false,
            search_everything: true,
            ..Settings::default()
        };
        let imported = local.imported(s.clone());
        assert_eq!(*imported.plugins, Catalog::default());
        assert!(
            !imported.plugins_enabled && !imported.compare_enabled && imported.search_everything
        );
        assert_eq!(IndexPlugin::selected(&imported), None);
        local.plugins_enabled = true;
        assert_eq!(
            IndexPlugin::selected(&local).is_some(),
            cfg!(feature = "standalone")
        );
        assert_eq!(s.imported(local).plugins, s.plugins);
        std::sync::Arc::make_mut(&mut s.plugins).remove();
        assert!(s.plugins.bindings.is_empty());
    }
    #[test]
    fn paths_are_atomic_arguments() {
        let a = Path::new(r"C:\A & B\100%.txt");
        let b = Path::new(r"D:\C D\(other).txt");
        assert_eq!(
            arguments(Protocol::Paths, false, [a, b]),
            [a.as_os_str(), b.as_os_str()]
        );
        for (dirs, kind) in [(false, "files"), (true, "folders")] {
            assert_eq!(
                arguments(Protocol::DirweaveV1, dirs, [a, b]),
                [
                    OsString::from("--dirweave-compare-v1"),
                    kind.into(),
                    a.into(),
                    b.into()
                ]
            );
        }
    }
}
