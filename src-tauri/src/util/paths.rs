use std::{fs, path::PathBuf};

use tauri::Manager;
use tauri::path::BaseDirectory;

use crate::config::{default_config, get_config};
use crate::{args, log};

fn create_if_not_exists(path: &PathBuf) {
  if fs::metadata(path).is_err() {
    match fs::create_dir_all(path) {
      Ok(()) => (),
      Err(e) => {
        log!("Error creating dir: {}", e);
      }
    };
  }
}

pub fn is_portable() -> bool {
  let current_exe = std::env::current_exe().unwrap_or_default();
  let portable_signifier = current_exe.parent().unwrap().join(".portable");

  fs::metadata(portable_signifier).is_ok()
}

pub fn get_config_dir() -> PathBuf {
  // First check for a local config file
  let current_exe = std::env::current_exe().unwrap_or_default();
  let local_config_dir = current_exe.parent().unwrap().to_path_buf();

  if is_portable() {
    return local_config_dir;
  }

  #[cfg(target_os = "windows")]
  let appdata = dirs::data_dir().unwrap_or_default();

  #[cfg(not(target_os = "windows"))]
  let appdata = dirs::config_dir().unwrap_or_default();

  let config_dir = appdata.join("dorion");

  create_if_not_exists(&config_dir);

  config_dir
}

pub fn get_config_file() -> PathBuf {
  let config_dir = get_config_dir();
  let config_file = config_dir.join("config.json");

  // Write default config if it doesn't exist
  if fs::metadata(&config_file).is_err() {
    fs::write(
      &config_file,
      serde_json::to_string_pretty(&default_config()).unwrap_or_default(),
    )
    .unwrap_or(());
  }

  config_file
}

pub fn config_is_local() -> bool {
  let current_exe = std::env::current_exe().unwrap_or_default();
  let local_config_dir = current_exe.parent().unwrap().join("config.json");

  fs::metadata(local_config_dir).is_ok()
}

pub fn get_plugin_dir() -> std::path::PathBuf {
  // First check for a local plugin dir
  let current_exe = std::env::current_exe().unwrap_or_default();
  let local_plugin_dir = current_exe.parent().unwrap().join("plugins");

  if is_portable() {
    // Create dir if it doesn't exist
    create_if_not_exists(&local_plugin_dir);

    return local_plugin_dir;
  }

  #[cfg(target_os = "windows")]
  let plugin_dir = dirs::home_dir()
    .unwrap_or_default()
    .join("dorion")
    .join("plugins");

  #[cfg(not(target_os = "windows"))]
  let plugin_dir = dirs::config_dir()
    .unwrap_or_default()
    .join("dorion")
    .join("plugins");

  create_if_not_exists(&plugin_dir);

  plugin_dir
}

pub fn get_theme_dir() -> std::path::PathBuf {
  // First see if there is a local theme dir
  let current_exe = std::env::current_exe().unwrap_or_default();
  let local_theme_dir = current_exe.parent().unwrap().join("themes");

  if is_portable() {
    // Create dir if it doesn't exist
    create_if_not_exists(&local_theme_dir);

    return local_theme_dir;
  }

  #[cfg(target_os = "windows")]
  let theme_dir = dirs::home_dir()
    .unwrap_or_default()
    .join("dorion")
    .join("themes");

  #[cfg(not(target_os = "windows"))]
  let theme_dir = dirs::config_dir()
    .unwrap_or_default()
    .join("dorion")
    .join("themes");

  create_if_not_exists(&theme_dir);

  // Also create theme cache dir
  let cache_dir = theme_dir.join("cache");

  create_if_not_exists(&cache_dir);

  theme_dir
}

pub fn get_extensions_dir() -> PathBuf {
  let current_exe = std::env::current_exe().unwrap_or_default();

  // Check for local/portable file paths
  if is_portable() {
    let extensions_folder = current_exe.parent().unwrap().join("extensions");

    create_if_not_exists(&extensions_folder);

    return extensions_folder;
  }

  #[cfg(target_os = "windows")]
  let extensions_dir = dirs::home_dir()
    .unwrap_or_default()
    .join("dorion")
    .join("extensions");

  #[cfg(not(target_os = "windows"))]
  let extensions_dir = dirs::config_dir()
    .unwrap_or_default()
    .join("dorion")
    .join("extensions");

  create_if_not_exists(&extensions_dir);

  extensions_dir
}

#[cfg(target_os = "windows")]
pub fn get_main_extension_path() -> PathBuf {
  let current_exe = std::env::current_exe().unwrap_or_default();

  // Check for local/portable file paths
  if is_portable() {
    let extension_folder = current_exe.parent().unwrap().join("extension");

    create_if_not_exists(&extension_folder);

    return extension_folder;
  }

  #[cfg(target_os = "windows")]
  let appdata = dirs::data_dir().unwrap_or_default();

  #[cfg(not(target_os = "windows"))]
  let appdata = dirs::config_dir().unwrap_or_default();

  let extension_dir = appdata.join("dorion").join("extension");

  create_if_not_exists(&extension_dir);

  extension_dir
}

// Profile and theme names end up as folder or file names
pub fn is_plain_name(name: &str) -> bool {
  // Windows drops trailing dots and spaces, so "..." would mean the parent folder
  if cfg!(windows) && name.ends_with(['.', ' ']) {
    return false;
  }

  let mut parts = std::path::Path::new(name).components();
  matches!(
    (parts.next(), parts.next()),
    (Some(std::path::Component::Normal(_)), None)
  )
}

pub fn current_profile() -> String {
  args::get_profile()
    .or_else(|| get_config().profile)
    .filter(|p| is_plain_name(p))
    .unwrap_or("default".to_string())
}

pub fn profiles_dir() -> PathBuf {
  let current_exe = std::env::current_exe().unwrap_or_default();

  // Check for local/portable file paths
  if is_portable() {
    let profile_folder = current_exe.parent().unwrap().join("profiles");

    create_if_not_exists(&profile_folder);

    return profile_folder;
  }

  // This is created automatically
  dirs::data_dir()
    .unwrap_or_default()
    .join("dorion")
    .join("profiles")
}

#[cfg(not(target_os = "linux"))]
pub fn get_webdata_dir() -> PathBuf {
  // Grab from args first, it should take precedence
  let profile = current_profile();
  let profiles = profiles_dir();
  let dir = profiles.join(profile).join("webdata");

  // as a precaution, ensure the directory exists
  create_if_not_exists(&dir);

  dir
}

#[cfg(target_os = "linux")]
pub fn get_cef_data_dir() -> PathBuf {
  let profile = current_profile();
  // Chromium profile names must be a single path component under the cache root
  let dir = dirs::cache_dir()
    .unwrap_or_else(std::env::temp_dir)
    .join("com.spikehd.dorion")
    .join("cef")
    .join(format!("dorion-{}", profile));

  create_if_not_exists(&dir);

  dir
}

pub fn updater_dir(win: &tauri::WebviewWindow<crate::Runtime>) -> PathBuf {
  let current_exe = std::env::current_exe().unwrap_or_default();

  if is_portable() {
    // This is a portable install, so we can use the local dir
    return current_exe.parent().unwrap().join("updater");
  }

  win
    .app_handle()
    .path()
    .resolve(PathBuf::from("updater"), BaseDirectory::Resource)
    .unwrap_or_default()
}

#[cfg(feature = "rpc")]
#[cfg(not(target_os = "macos"))]
pub fn custom_detectables_path() -> PathBuf {
  let current_exe = std::env::current_exe().unwrap_or_default();

  if is_portable() {
    // This is a portable install, so we can use the local dir
    return current_exe.parent().unwrap().join("detectables.json");
  }

  #[cfg(target_os = "windows")]
  let appdata = dirs::data_dir().unwrap_or_default();

  #[cfg(not(target_os = "windows"))]
  let appdata = dirs::config_dir().unwrap_or_default();

  appdata.join("dorion").join("detectables.json")
}

pub fn log_file_path() -> PathBuf {
  let current_exe = std::env::current_exe().unwrap_or_default();

  if is_portable() {
    // This is a portable install, so we can use the local dir
    return current_exe
      .parent()
      .unwrap()
      .join("logs")
      .join("latest.log");
  }

  #[cfg(target_os = "windows")]
  let appdata = dirs::data_dir().unwrap_or_default();

  #[cfg(not(target_os = "windows"))]
  let appdata = dirs::config_dir().unwrap_or_default();

  appdata.join("dorion").join("logs").join("latest.log")
}
