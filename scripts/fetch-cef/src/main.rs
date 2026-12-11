use std::{env, fs, path::Path, process::Command};

use anyhow::{bail, Context, Result};
use download_cef::{CefIndex, OsAndArch};

fn main() -> Result<()> {
    let target = match env::args().nth(1) {
        Some(target) => target,
        None => host_triple()?,
    };
    let version = cef_version_from_lock()?;
    let os_arch = OsAndArch::try_from(target.as_str())
        .with_context(|| format!("unsupported target {target}"))?;

    let location = manifest_dir()
        .join("../../src-tauri/target/cef")
        .join(&version);
    let extracted = location.join(os_arch.to_string());

    if !extracted.join("archive.json").is_file() {
        eprintln!("Fetching CEF {version} for {target}");
        fs::create_dir_all(&location)?;

        let url = download_cef::default_download_url();
        let index = CefIndex::download_from(&url)?;
        let platform = index.platform(&target)?;
        let cef = platform.version(&version)?;
        let archive = cef.download_archive_from(&url, &location, false)?;
        let extracted = download_cef::extract_target_archive(&target, &archive, &location, false)?;
        cef.write_archive_json(&extracted)?;
        let _ = fs::remove_file(&archive);
    }

    println!("{}", extracted.canonicalize()?.display());
    Ok(())
}

fn manifest_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn host_triple() -> Result<String> {
    let output = Command::new("rustc").arg("-vV").output()?;
    if !output.status.success() {
        bail!("rustc -vV failed");
    }

    String::from_utf8(output.stdout)?
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .map(str::to_owned)
        .context("rustc -vV did not report a host triple")
}

fn cef_version_from_lock() -> Result<String> {
    let lock_path = manifest_dir().join("../../src-tauri/Cargo.lock");
    let lock = fs::read_to_string(&lock_path)
        .with_context(|| format!("failed to read {}", lock_path.display()))?;

    let mut name = None;
    for line in lock.lines() {
        if line.trim() == "[[package]]" {
            name = None;
        } else if let Some(value) = line.strip_prefix("name = \"") {
            name = Some(value.trim_end_matches('"'));
        } else if name == Some("cef-dll-sys") {
            if let Some(value) = line.strip_prefix("version = \"") {
                return Ok(download_cef::default_version(value.trim_end_matches('"')));
            }
        }
    }

    bail!(
        "could not find the cef-dll-sys package version in {}",
        lock_path.display()
    )
}
