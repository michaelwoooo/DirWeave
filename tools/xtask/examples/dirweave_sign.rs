//! Local publisher only. Nothing in the app or in a release archive needs the private key.
#[cfg(not(windows))]
fn main() {
    eprintln!("DirWeave release signing requires Windows DPAPI");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use anyhow::{Context as _, ensure};
    use std::{
        fs,
        io::Write as _,
        path::{Path, PathBuf},
    };
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    fn dpapi(mut bytes: Vec<u8>, protect: bool) -> anyhow::Result<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: bytes.len().try_into()?,
            pbData: bytes.as_mut_ptr(),
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: input borrows the live buffer. On success DPAPI owns the nonempty
        // result until LocalFree; no UI and no machine-wide key scope.
        unsafe {
            if protect {
                CryptProtectData(
                    &raw const input,
                    windows::core::PCWSTR::null(),
                    None,
                    None,
                    None,
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &raw mut output,
                )?;
            } else {
                CryptUnprotectData(
                    &raw const input,
                    None,
                    None,
                    None,
                    None,
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &raw mut output,
                )?;
            }
            bytes.fill(0);
            let data = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
            let copy = data.to_vec();
            data.fill(0);
            let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
            Ok(copy)
        }
    }

    let private = PathBuf::from(std::env::var_os("USERPROFILE").context("USERPROFILE")?)
        .join(".dirweave-release")
        .join("update-key.dpapi");
    let public = Path::new("installer/dirweave.pub");
    let mut args = std::env::args().skip(1);
    let action = args.next().context("Expected init or sign")?;
    ensure!(
        action == "sign" || action == "init",
        "Expected init or sign"
    );
    if action == "init" {
        ensure!(
            !private.try_exists()? && !public.try_exists()?,
            "Refusing to replace a signing identity"
        );
        let pair = minisign::KeyPair::generate_unencrypted_keypair()?;
        let encrypted = dpapi(pair.sk.to_bytes(), true)?;
        fs::create_dir_all(private.parent().context("private key directory")?)?;
        fs::File::create_new(&private)?.write_all(&encrypted)?;
        fs::File::create_new(public)?.write_all(pair.pk.to_base64().as_bytes())?;
        println!("Created a Windows-user-protected signing identity and installer/dirweave.pub");
        return Ok(());
    }
    let version = args.next().context("sign VERSION OUTPUT_DIR")?;
    ensure!(
        version.split('.').count() == 3 && version.split('.').all(|n| n.parse::<u16>().is_ok()),
        "Expected stable release version"
    );
    let dir = PathBuf::from(args.next().context("output directory")?);
    let pk = minisign::PublicKey::from_base64(fs::read_to_string(public)?.trim())?;
    let mut raw = dpapi(
        fs::read(private).context("Existing DirWeave signing identity required")?,
        false,
    )?;
    let sk = minisign::SecretKey::from_bytes(&raw)?;
    raw.fill(0);
    for suffix in [
        "x64-Setup.exe",
        "x64-Portable.exe",
        "notes.md",
        "changelog.zh-CN.md",
        "changelog.zh-TW.md",
        "Source.zip",
    ] {
        let asset = format!("DirWeave-{version}-{suffix}");
        let file = dir.join(&asset);
        let signature = minisign::sign(
            Some(&pk),
            &sk,
            fs::File::open(&file)?,
            Some(&format!("file:{asset} version:{version}")),
            Some("DirWeave update signature"),
        )?;
        minisign::verify(&pk, &signature, fs::File::open(&file)?, true, false, false)?;
        fs::File::create_new(dir.join(format!("{asset}.minisig")))?
            .write_all(signature.to_string().as_bytes())?;
        println!("Signed and verified {asset}");
    }
    Ok(())
}
