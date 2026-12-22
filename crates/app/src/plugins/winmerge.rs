//! Offline, process-isolated WinMerge. Nothing is extracted during discovery or startup.
use super::Problem;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Cursor};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

static ARCHIVE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/winmerge.zip"));
const DIGEST: &[u8; 32] = include_bytes!(concat!(env!("OUT_DIR"), "/winmerge.sha256"));
pub(super) const INCLUDED: bool = !ARCHIVE.is_empty();
const PROGRAM: &str = "WinMergeU.exe";
const PROGRAM_SHA256: &str = "866bd9e27644bc15df4f2ac3cb1eb6bbc320feb9006d73dff3eec9820af4bde4";

fn unpack(root: &Path) -> io::Result<(PathBuf, File)> {
    if !INCLUDED || Sha256::digest(ARCHIVE).as_slice() != DIGEST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(ARCHIVE))?;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index)?;
        let relative = entry.enclosed_name().ok_or(io::ErrorKind::InvalidData)?;
        let relative = relative
            .strip_prefix("WinMerge")
            .map_err(|_| io::ErrorKind::InvalidData)?;
        let dest = root.join(relative);
        fs::create_dir_all(dest.parent().ok_or(io::ErrorKind::InvalidData)?)?;
        let mut out = File::create_new(dest)?;
        if io::copy(&mut entry, &mut out)? != entry.size() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    }
    let program = root.join(PROGRAM);
    // FILE_SHARE_READ prevents changes between checking the extracted image and spawning it.
    let mut held = File::options().read(true).share_mode(1).open(&program)?;
    let mut bytes = Vec::new();
    io::copy(&mut held, &mut bytes)?;
    if !arke_core::format::hex(&Sha256::digest(&bytes)).eq_ignore_ascii_case(PROGRAM_SHA256) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok((program, held))
}

fn command(program: &Path, folders: bool, paths: [&Path; 2]) -> Command {
    let mut cmd = Command::new(program);
    // Never reuse the user's WinMerge instance, preferences or recent-file list.
    cmd.args(["/s-", "/u", "/noprefs"]);
    if folders {
        cmd.arg("/r");
    }
    cmd.args(paths);
    cmd
}

pub(super) fn compare(
    folders: bool,
    paths: [&Path; 2],
    shell: &dyn crate::shell::Shell,
) -> Result<(), Problem> {
    let temp = std::env::temp_dir();
    if !temp.is_absolute() || !shell.is_local_disk(&temp) {
        return Err(Problem::Launch);
    }
    let work = tempfile::Builder::new()
        .prefix("DirWeave-WinMerge-")
        .tempdir_in(temp)
        .map_err(|_| Problem::Launch)?;
    let (program, held) = unpack(work.path()).map_err(|_| Problem::Launch)?;
    let mut child = command(&program, folders, paths)
        .current_dir(work.path())
        .spawn()
        .map_err(|_| Problem::Launch)?;
    drop(held);
    // This is the comparison worker. Keep the language and filter files until the window closes.
    let status = child.wait().map_err(|_| Problem::Launch)?;
    if !status.success() {
        return Err(Problem::Launch);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolated_arguments_do_not_split_local_paths() {
        let paths = [Path::new(r"C:\A & B\left"), Path::new(r"D:\100%\right")];
        for folders in [false, true] {
            let cmd = command(Path::new(PROGRAM), folders, paths);
            let args: Vec<_> = cmd.get_args().collect();
            assert_eq!(&args[..3], ["/s-", "/u", "/noprefs"]);
            assert_eq!(args.len(), if folders { 6 } else { 5 });
            if folders {
                assert_eq!(args[3], "/r");
            }
            assert_eq!(&args[args.len() - 2..], paths.map(Path::as_os_str));
        }
    }

    #[test]
    fn verified_bundle_is_self_contained_and_never_overwrites() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        if !INCLUDED {
            assert!(unpack(root).is_err());
            return;
        }
        let (program, held) = unpack(root).unwrap();
        assert_eq!(program, root.join(PROGRAM));
        assert_eq!(held.metadata().unwrap().len(), 6_911_296);
        for name in [
            "COPYING",
            "Languages/ChineseSimplified.po",
            "Languages/ChineseTraditional.po",
            "Filters/XML_html.flt",
            "ColorSchemes/Default.ini",
        ] {
            assert!(root.join(name).is_file());
        }
        assert!(!root.join("Register.bat").exists());
        assert!(!root.join("Commands").exists());
        assert!(unpack(root).is_err());
    }
}
