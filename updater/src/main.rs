use pico_args::Arguments;
use std::path::PathBuf;

#[cfg(not(target_os = "linux"))]
use crate::github::{download_release, get_release};
#[cfg(not(target_os = "linux"))]
mod github;

// Fun fact: this little executable is in charge of replacing itself. Try to be nice to it.
struct UpdaterArguments {
  main: bool,
  #[cfg(target_os = "windows")]
  local: bool,
}

pub fn main() {
  let mut pargs = Arguments::from_env();
  let args = UpdaterArguments {
    main: pargs.contains("--main"),
    #[cfg(target_os = "windows")]
    local: pargs.contains("--local"),
  };

  if args.main {
    #[cfg(target_os = "windows")]
    if args.local {
      if let Err(e) = update_portable(&mut pargs) {
        eprintln!("Portable update failed: {e}");
      }
      return;
    }

    update_main();
  }
}

pub fn elevate() {
  #[cfg(target_os = "windows")]
  reopen_as_elevated();

  #[cfg(not(target_os = "windows"))]
  sudo::escalate_if_needed().expect("Failed to escalate as root");
}

pub fn needs_to_elevate(path: PathBuf) -> bool {
  let mut test_file = path;
  test_file.push("test");

  let write_perms = match std::fs::write(&test_file, "") {
    Ok(()) => {
      std::fs::remove_file(test_file).expect("Failed to remove test file");
      true
    }
    Err(e) => {
      println!("Error writing test file: {}", e);
      false
    }
  };

  !write_perms
}

#[cfg(target_os = "windows")]
pub fn reopen_as_elevated() {
  let install = std::env::current_exe().unwrap_or_default();

  let mut binding = std::process::Command::new("powershell.exe");
  let cmd = binding.arg("-command").arg(format!(
    "Start-Process -filepath '{}' -verb runas -ArgumentList @({})",
    install.into_os_string().into_string().unwrap(),
    std::env::args()
      .skip(1)
      .map(|arg| format!("'\"{arg}\"'"))
      .collect::<Vec<String>>()
      .join(",")
  ));

  println!("Executing: {:?}", cmd);

  let mut process = match cmd.spawn() {
    Ok(p) => p,
    Err(e) => {
      eprintln!("Failed to spawn updater process: {}", e);
      return;
    }
  };

  match process.wait() {
    Ok(_) => (),
    Err(e) => {
      eprintln!("Failed to wait for updater process: {}", e);
      return;
    }
  }

  std::process::exit(0);
}

#[cfg(target_os = "windows")]
pub fn update_main() {
  let release = match get_release("SpikeHD", "Dorion") {
    Ok(release) => release,
    Err(e) => {
      println!("Failed to get release: {}", e);
      return;
    }
  };

  println!("Latest Dorion release: {}", release.tag_name);

  let mut release_name = String::new();

  for name in release.release_names {
    if name.ends_with(".msi") {
      release_name = name;
      break;
    }
  }

  let path = std::env::temp_dir();

  println!("Downloading {}...", release_name);

  let release_path = download_release(
    "SpikeHD",
    "Dorion",
    release.tag_name.clone(),
    release_name.clone(),
    path.clone(),
  );

  println!("Attempting to kill Dorion process...");

  let mut cmd = std::process::Command::new("taskkill");
  cmd.arg("/F");
  cmd.arg("/IM");
  cmd.arg("Dorion.exe");

  match cmd.spawn() {
    Ok(mut p) => p.wait().unwrap(),
    Err(e) => {
      println!("Failed to kill Dorion process: {}", e);
      return;
    }
  };

  println!("Installing {:?}...", release_path.clone());

  let mut cmd = std::process::Command::new("msiexec");
  cmd.arg("/i");
  cmd.arg(release_path.into_os_string().into_string().unwrap());

  println!("Running {:?}", cmd);

  match cmd.spawn() {
    Ok(_) => (),
    Err(e) => {
      println!("Failed to kill Dorion process: {}", e);
    }
  };

  std::process::exit(0);
}

#[cfg(target_os = "windows")]
fn update_portable(args: &mut Arguments) -> Result<(), Box<dyn std::error::Error>> {
  use ring::digest::{SHA256, digest};
  use std::{
    io::{Cursor, Read},
    process::Command,
  };

  // The CI-built updater may be x64 even when Dorion itself is ARM64.
  let suffix = match args.value_from_str::<_, String>("--arch")?.as_str() {
    "aarch64" => "_win_arm64_portable.zip",
    "x86_64" => "_win64_portable.zip",
    _ => return Err("Unsupported Dorion architecture".into()),
  };
  let release = get_release("SpikeHD", "Dorion")?;
  let name = release
    .release_names
    .iter()
    .find(|name| name.ends_with(suffix))
    .ok_or("No matching portable package")?;
  let expected = release.digests.get(name).ok_or("Missing release digest")?;
  let url = format!(
    "https://github.com/SpikeHD/Dorion/releases/download/{}/{name}",
    release.tag_name
  );
  let mut bytes = Vec::new();
  ureq::get(&url)
    .set("User-Agent", "Dorion")
    .call()?
    .into_reader()
    .read_to_end(&mut bytes)?;

  // Extract the same bytes we verified, without reopening a shared temp file.
  let hash = digest(&SHA256, &bytes);
  let actual = hash
    .as_ref()
    .iter()
    .fold(String::from("sha256:"), |mut s, b| {
      use std::fmt::Write;
      write!(s, "{b:02x}").unwrap();
      s
    });
  if &actual != expected {
    return Err("Portable package digest mismatch".into());
  }
  let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
  for name in ["Dorion.exe", "updater.exe"] {
    if !archive.by_name(name)?.is_file() {
      return Err("Invalid portable package".into());
    }
  }

  let exe = std::env::current_exe()?;
  let dir = exe.parent().ok_or("Missing install directory")?;
  let dorion = dir.join("Dorion.exe");
  let status = Command::new("taskkill")
    .args(["/F", "/IM", "Dorion.exe"])
    .status()?;
  if !status.success() {
    return Err("Could not stop Dorion".into());
  }

  let result = install_portable(&dorion, &exe, || {
    archive.extract(dir).map_err(std::io::Error::from)
  });
  let restart = Command::new(&dorion).spawn();
  result?;
  remove_old_updater(&exe.with_extension("old"));
  restart?;
  Ok(())
}

#[cfg(any(target_os = "windows", test))]
fn install_portable(
  dorion: &std::path::Path,
  updater: &std::path::Path,
  extract: impl FnOnce() -> std::io::Result<()>,
) -> std::io::Result<()> {
  use std::{
    fs,
    time::{Duration, Instant},
  };

  let deadline = Instant::now() + Duration::from_secs(30);
  while let Err(e) = fs::OpenOptions::new().write(true).open(dorion) {
    if Instant::now() >= deadline {
      return Err(e);
    }
    std::thread::sleep(Duration::from_millis(250));
  }

  let old_app = dorion.with_extension("old");
  let old_updater = updater.with_extension("old");
  fs::rename(dorion, &old_app)?;
  if let Err(e) = fs::rename(updater, &old_updater) {
    fs::rename(old_app, dorion)?;
    return Err(e);
  }
  if let Err(e) = extract() {
    // Attempt both restores even if one of the files is locked.
    let app = fs::rename(old_app, dorion);
    let helper = fs::rename(old_updater, updater);
    app.and(helper)?;
    return Err(e);
  }
  if let Err(e) = fs::remove_file(old_app) {
    eprintln!("Could not clean up Dorion.old: {e}");
  }
  Ok(())
}

// We cannot delete the file we are currently running from, so we politely ask PowerShell
// to do it for us once we are gone.
#[cfg(target_os = "windows")]
fn remove_old_updater(old_updater: &std::path::Path) {
  const SCRIPT: &str = "\
Wait-Process -Id {pid} -ErrorAction SilentlyContinue
foreach ($i in 1..10) {
  Remove-Item -LiteralPath '{path}' -Force -ErrorAction SilentlyContinue
  if (-not (Test-Path -LiteralPath '{path}')) { break }
  Start-Sleep -Milliseconds 300
}";

  let script = SCRIPT
    .replace("{pid}", &std::process::id().to_string())
    .replace(
      "{path}",
      &old_updater.display().to_string().replace('\'', "''"),
    );

  let _ = std::process::Command::new("powershell")
    .args(["-NoProfile", "-NonInteractive", "-Command", &script])
    .spawn();
}

#[cfg(target_os = "macos")]
pub fn update_main() {
  let release = match get_release("SpikeHD", "Dorion") {
    Ok(release) => release,
    Err(e) => {
      println!("Failed to get release: {}", e);
      return;
    }
  };

  println!("Latest Dorion release: {}", release.tag_name);

  let mut release_name = String::new();

  for name in release.release_names {
    let arch = if cfg!(target_arch = "x86_64") {
      "x64"
    } else {
      "aarch64"
    };

    if name.ends_with(".dmg") && name.contains(arch) {
      release_name = name;
      break;
    }
  }

  let path = std::env::temp_dir();

  println!("Downloading {}...", release_name);

  let release_path = download_release(
    "SpikeHD",
    "Dorion",
    release.tag_name.clone(),
    release_name.clone(),
    path.clone(),
  );

  println!("Opening {:?}...", release_path.clone());

  let mut cmd = std::process::Command::new("open");
  cmd.arg(release_path);

  match cmd.spawn() {
    Ok(_) => {}
    Err(e) => {
      println!("Failed to open DMG: {:?}", e);
      return;
    }
  }

  println!("Attempting to kill Dorion process...");

  let mut cmd = std::process::Command::new("pkill");
  cmd.arg("-9");
  cmd.arg("Dorion");

  match cmd.spawn() {
    Ok(_) => {}
    Err(e) => {
      println!("Failed to kill Dorion: {:?}", e);
    }
  }

  std::process::exit(0);
}

#[cfg(target_os = "linux")]
pub fn update_main() {}

#[test]
fn restores_both_executables_after_partial_extraction() -> std::io::Result<()> {
  use std::fs;
  let dir = std::env::temp_dir().join(format!("dorion-test-{}", std::process::id()));
  fs::create_dir(&dir)?;
  let app = dir.join("Dorion.exe");
  let updater = dir.join("updater.exe");
  fs::write(&app, "original app")?;
  fs::write(&updater, "original updater")?;
  let result = install_portable(&app, &updater, || {
    fs::write(&app, "partial")?;
    fs::write(&updater, "partial")?;
    Err(std::io::Error::other("extraction failed"))
  });
  assert_eq!(result.unwrap_err().to_string(), "extraction failed");
  assert_eq!(fs::read_to_string(app)?, "original app");
  assert_eq!(fs::read_to_string(updater)?, "original updater");
  fs::remove_dir_all(dir)
}
