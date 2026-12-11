#![cfg_attr(
  all(not(debug_assertions), target_os = "windows"),
  windows_subsystem = "windows"
)]

#[cfg(target_os = "macos")]
use notify_rust::set_application;
#[cfg(not(target_os = "macos"))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::{env, str::FromStr, time::Duration};
#[cfg(not(target_os = "macos"))]
use tauri::webview::NewWindowResponse;
use tauri::{Manager, Url, WebviewWindowBuilder};
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_plugin_window_state::{AppHandleExt, StateFlags};

use config::{Config, get_config, set_config};
use injection::{
  client_mod::{self, load_mods_js},
  injection_runner::{self, PREINJECT},
  local_html, plugin, theme,
};
use processors::{css_preprocess, js_preprocess};
use profiles::init_profiles_folders;
#[cfg(target_os = "linux")]
use util::paths::get_cef_data_dir;
#[cfg(not(target_os = "linux"))]
use util::paths::get_webdata_dir;
use util::{
  helpers,
  logger::log,
  notifications,
  paths::is_portable,
  window_helpers::{self, clear_cache_check},
};

use crate::{
  functionality::{configure::configure, extension::load_extensions, window::setup_autostart},
  util::{
    logger,
    url::{get_client_app_url, get_client_url},
    window_helpers::ultrashow,
  },
};

#[cfg(target_os = "linux")]
fn data_dir() -> std::path::PathBuf {
  get_cef_data_dir()
}

#[cfg(not(target_os = "linux"))]
fn data_dir() -> std::path::PathBuf {
  get_webdata_dir()
}

mod args;
mod config;
mod functionality;
mod gpu;
mod injection;
#[cfg(target_os = "linux")]
mod permissions;
mod processors;
mod profiles;
mod release;
mod util;
mod window;

#[cfg(target_os = "linux")]
type Runtime = tauri_runtime_cef::CefRuntime<tauri::EventLoopMessage>;
#[cfg(not(target_os = "linux"))]
type Runtime = tauri::Wry;

const HASH: Option<&'static str> = std::option_env!("GIT_HASH");

#[cfg(not(target_os = "macos"))]
static POPOUT_COUNTER: AtomicU64 = AtomicU64::new(0);

#[cfg(target_os = "windows")]
pub fn additional_args() {
  // We set some of these internally, so make sure they stick around if we are about to add more
  let browser_args = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").unwrap_or_default();
  let new_args = args::get_webview_args();

  unsafe {
    std::env::set_var(
      "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
      format!("{browser_args} {new_args}"),
    );
  };

  log!("Running with the following WebView2 arguments: {browser_args} {new_args}");
}

#[tauri::command]
fn git_hash() -> String {
  HASH.unwrap_or("Unknown").to_string()
}

#[tauri::command]
fn should_disable_plugins() -> bool {
  args::is_safemode()
}

fn main() {
  // Handle CEF helper args before main arg processing
  #[cfg(target_os = "linux")]
  if std::env::args().any(|arg| arg.starts_with("--type=")) {
    tauri_runtime_cef::run_cef_helper_process();
    return;
  }

  #[cfg(target_os = "linux")]
  if std::env::var_os("DORION_CEF_ARG_REEXEC").is_none() {
    let argv = std::env::args_os().collect::<Vec<_>>();

    if !argv.iter().any(|arg| arg == "--no-sandbox") {
      unsafe {
        std::env::set_var("DORION_CEF_ARG_REEXEC", "1");
      }
      let exe = std::env::current_exe().unwrap_or_else(|_| argv[0].clone().into());
      let err = std::os::unix::process::CommandExt::exec(
        std::process::Command::new(&exe)
          .args(&argv[1..])
          .arg("--no-sandbox"),
      );

      eprintln!("[dorion] CEF --no-sandbox re-exec failed: {err}");
      std::process::exit(1);
    }
  }

  if args::is_help() {
    return;
  }

  // Ensure config is created
  Config::init();

  // Also init logging
  logger::init(true);

  std::panic::set_hook(Box::new(|info| {
    let payload = info.payload();
    let message = payload
      .downcast_ref::<&str>()
      .copied()
      .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
      .unwrap_or("<non-string panic payload>");
    let location = info
      .location()
      .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
      .unwrap_or_else(|| "<unknown location>".to_string());

    log!("Panic occurred at {location}: {message}");
  }));
  #[cfg(target_os = "windows")]
  log!("Are we on Windows 7: {}", helpers::is_windows_7());

  let mut config = get_config();

  // Check if the deprecated theme option is being used
  if config.themes.is_none()
    && let Some(theme) = config.theme
  {
    // If this is "none" then it's fine to leave the vec empty
    if theme != "none" {
      log!("Deprecated theme option detected, using \"none\" and setting `themes` instead...");

      config.themes = Option::from(vec![theme]);
      config.theme = Option::from("none".to_string());

      set_config(config.clone());
    }
  }

  // before anything else, check if the clear_cache file exists
  clear_cache_check();

  // Run the steps to init profiles
  init_profiles_folders();

  // maybe disable hardware acceleration for windows
  if config.disable_hardware_accel.unwrap_or(false) {
    #[cfg(target_os = "windows")]
    gpu::disable_hardware_accel_windows();
  }

  log!("Are we portable? {}", is_portable());

  let context = tauri::generate_context!("tauri.conf.json");

  #[cfg(target_os = "windows")]
  let mut winrt_identity_registration =
    match util::winrt_identity::register(&context.config().identifier) {
      Ok(registration) => {
        if registration.created_shortcut() {
          log!(
            "Created temporary WinRT notification shortcut: {}",
            registration.shortcut_path().display()
          );
        } else {
          log!(
            "Using pre-existing WinRT notification shortcut: {}",
            registration.shortcut_path().display()
          );
        }

        Some(registration)
      }

      Err(error) => {
        log!("Failed to register WinRT notification identity: {}", error);

        None
      }
    };

  let url = get_client_app_url();

  #[cfg(target_os = "macos")]
  set_application(&context.config().identifier)
    .unwrap_or_else(|e| log!("Failed to set application: {:?}", e));

  log!(
    "Starting Dorion version v{}",
    context
      .config()
      .version
      .as_ref()
      .unwrap_or(&String::from("0.0.0"))
  );
  log!(
    "Opening Discord {}",
    config.client_type.unwrap_or("default".to_string())
  );

  let parsed = reqwest::Url::parse(&url).unwrap();
  let url_ext = tauri::WebviewUrl::External(parsed);
  let client_mods = load_mods_js();

  #[cfg(target_os = "windows")]
  additional_args();

  #[allow(clippy::single_match)]
  #[allow(unused_mut)]
  let mut builder = tauri::Builder::<Runtime>::new();

  if !config.multi_instance.unwrap_or(false) {
    builder = builder.plugin(tauri_plugin_single_instance::init(
      move |app, _argv, _cwd| {
        if let Some(win) = app.get_webview_window("main") {
          ultrashow(win);
        }
      },
    ));
  }

  #[cfg(target_os = "linux")]
  {
    let mut command_line_args = vec![
      ("--no-sandbox".into(), None),
      ("--disable-gpu-sandbox".into(), None),
      ("enable-logging".into(), Some("stderr".into())),
      ("v".into(), Some("1".into())),
    ];

    if config.disable_hardware_accel.unwrap_or(false) {
      log!("Hardware acceleration disabled");
      command_line_args.push(("--disable-gpu".into(), None));
      command_line_args.push(("--disable-gpu-compositing".into(), None));
    }

    if let Ok(port) = std::env::var("DORION_DEBUG_PORT") {
      command_line_args.push(("remote-debugging-port".into(), Some(port)));
    }

    // unused Chromium features
    command_line_args.push(("disable-features".into(), Some("Autofill,SidePanel,Collaboration,WebBluetooth,Geolocation,Translate,Prerender,Prefetch,Shopping,MediaSession,PrivacySandbox".into())));
    command_line_args.push(("renderer-process-limit".into(), Some("1".into())));

    // semicolon-separated extra Chromium switches, "name" or "name=value"
    if let Ok(extra) = std::env::var("DORION_EXTRA_CEF_ARGS") {
      for arg in extra.split(';').filter(|a| !a.is_empty()) {
        let (name, value) = arg.split_once('=').unwrap_or((arg, ""));
        command_line_args.push((
          name.to_string(),
          (!value.is_empty()).then_some(value.to_string()),
        ));
      }
    }

    tauri_runtime_cef::configure(tauri_runtime_cef::CefConfig {
      identifier: context.config().identifier.clone(),
      command_line_args,
      ..Default::default()
    });

    tauri_runtime_cef::set_permission_policy(|request, responder| {
      if permissions::is_allowed(&request) {
        responder.allow();
      } else {
        responder.deny(tauri_runtime_cef::DenyReason::PolicyDenied);
      }
    });

    tauri_runtime_cef::set_popup_policy(|req| req.url.starts_with("about:devtools"));
    tauri_runtime_cef::set_bypass_csp_policy(|req| req.webview_label == "main");
  }

  let app = builder
    .plugin(tauri_plugin_deep_link::init())
    .plugin(tauri_plugin_http::init())
    .plugin(tauri_plugin_shell::init())
    .plugin(tauri_plugin_autostart::init(
      tauri_plugin_autostart::MacosLauncher::LaunchAgent,
      Some(vec!["--startup"]),
    ))
    .plugin(tauri_plugin_process::init())
    .plugin(
      tauri_plugin_prevent_default::Builder::new()
        .with_flags(tauri_plugin_prevent_default::Flags::FIND)
        .build(),
    )
    .plugin(tauri_plugin_window_state::Builder::new().build())
    .invoke_handler(tauri::generate_handler![
      should_disable_plugins,
      git_hash,
      functionality::extension::extension_injected,
      functionality::window::minimize,
      functionality::window::toggle_maximize,
      functionality::window::set_decorations,
      functionality::window::close,
      css_preprocess::clear_css_cache,
      css_preprocess::localize_imports,
      js_preprocess::localize_all_js,
      local_html::get_index,
      local_html::get_extra_css,
      notifications::notification_count,
      notifications::send_notification,
      plugin::load_plugins,
      plugin::get_plugin_list,
      plugin::toggle_plugin,
      plugin::toggle_preload,
      plugin::get_plugin_import_urls,
      client_mod::available_mods,
      client_mod::load_mods_css,
      profiles::get_profile_list,
      profiles::get_current_profile_folder,
      profiles::create_profile,
      profiles::delete_profile,
      release::do_update,
      release::update_check,
      #[cfg(feature = "rpc")]
      #[cfg(not(target_os = "macos"))]
      functionality::rpc::get_windows,
      #[cfg(feature = "rpc")]
      #[cfg(not(target_os = "macos"))]
      functionality::rpc::get_local_detectables,
      #[cfg(feature = "hotkeys")]
      #[cfg(not(target_os = "macos"))]
      functionality::hotkeys::get_keybinds,
      #[cfg(feature = "hotkeys")]
      #[cfg(not(target_os = "macos"))]
      functionality::hotkeys::set_keybinds,
      #[cfg(feature = "hotkeys")]
      #[cfg(not(target_os = "macos"))]
      functionality::hotkeys::set_keybind,
      #[cfg(feature = "hotkeys")]
      #[cfg(all(not(target_os = "macos"), not(target_os = "linux")))]
      functionality::hotkeys::trigger_keys_pressed,
      functionality::tray::set_tray_icon,
      injection_runner::get_injection_js,
      config::get_config,
      config::set_config,
      config::read_config_file,
      config::write_config_file,
      config::default_config,
      helpers::restart_in_safemode,
      theme::get_themes,
      theme::get_theme_names,
      theme::get_enabled_themes,
      theme::theme_from_link,
      helpers::get_platform,
      helpers::open_themes,
      helpers::open_plugins,
      helpers::open_extensions,
      helpers::fetch_image,
      #[cfg(feature = "blur")]
      window::blur::available_blurs,
      #[cfg(feature = "blur")]
      window::blur::apply_effect,
      // window::blur::remove_effect,
      window_helpers::remove_top_bar,
      window_helpers::set_clear_cache,
      window_helpers::ultrashow,
      window_helpers::window_zoom_level,
      util::color::get_os_accent,
    ])
    .on_window_event(|window, event| match event {
      tauri::WindowEvent::Focused(true) => {
        // Stop flashing the taskbar icon
        let _ = window.request_user_attention(None);
      }
      tauri::WindowEvent::Resized { .. } => {
        // Sleep for a millisecond (blocks the thread but it doesn't really matter)
        // https://github.com/tauri-apps/tauri/issues/6322#issuecomment-1448141495
        std::thread::sleep(Duration::from_micros(1));
      }
      tauri::WindowEvent::Destroyed => {
        log!("Destroyed window");
        functionality::cache::maybe_clear_cache();
      }
      tauri::WindowEvent::CloseRequested { api, .. } => {
        // Just hide the window if the config calls for it
        if get_config().sys_tray.unwrap_or(false) {
          // https://github.com/tauri-apps/tauri/issues/3084#issuecomment-1477675840
          #[cfg(target_os = "macos")]
          tauri::AppHandle::<crate::Runtime>::hide(window.app_handle()).unwrap_or_default();

          #[cfg(not(target_os = "macos"))]
          window.hide().unwrap_or_default();
          api.prevent_close();
        }

        log!("Closing window");

        window
          .app_handle()
          .save_window_state(StateFlags::all())
          .unwrap_or_default();
      }
      _ => {}
    })
    .setup(move |app: &mut tauri::App<crate::Runtime>| {
      // Init plugin list
      plugin::get_new_plugins();

      #[cfg(target_os = "linux")]
      {
        if let Err(err) = gtk::init() {
          log!("gtk::init failed: {}", err);
          return Err(std::io::Error::other(
            format!("gtk::init failed: {err}"),
          )
          .into());
        }
        tauri_runtime_cef::install_x_error_handlers();
      }

      let config = get_config();
      let preinject = PREINJECT.clone();
      let title = format!("Dorion - v{}", app.package_info().version);
      let mut win = WebviewWindowBuilder::new(app, "main", url_ext)
        .title(title.as_str())
        .resizable(true)
        .min_inner_size(800.0, 600.0)
        .disable_drag_drop_handler()
        .data_directory(data_dir())
        // Prevent flickering by starting hidden, and show later
        .visible(false)
        .decorations(true)
        .shadow(true)
        .transparent(
          config.blur.unwrap_or("none".to_string()) != "none"
        )
        .background_color(tauri::window::Color(47, 49, 54, 255))
        .zoom_hotkeys_enabled(false)
        .browser_extensions_enabled(true);

      #[cfg(target_os = "macos")]
      if !config.use_native_titlebar.unwrap_or(false) {
        win = win
          .title_bar_style(tauri::TitleBarStyle::Overlay)
          .hidden_title(true);
      }

      let init_script = if args::is_safemode() {
        "".to_string()
      } else {
        // Preinject is bundled with "use strict" so we put it in it's own function to prevent potential client mod issues
        format!("console.log(window.location);if(window.__DORION_INIT__) {{throw new Error('Dorion already began initializing');}} window.__DORION_INIT__ = true; {preinject};{client_mods}")
      };

      if !init_script.is_empty() {
        win = win.initialization_script(init_script.as_str());
      }

      #[cfg(not(target_os = "macos"))]
      {
        let app_handle = app.handle().clone();
        // Popouts get the injection script too
        let popout_init = init_script;
        win = win.on_new_window(move |url, features| {
          let label = format!("popout-{}", POPOUT_COUNTER.fetch_add(1, Ordering::Relaxed));
          let app_handle = app_handle.clone();

          let mut builder = WebviewWindowBuilder::new(
              &app_handle,
              label,
              tauri::WebviewUrl::External(url),
            )
            .data_directory(data_dir())
            .browser_extensions_enabled(true)
            .title("Popout")
            .window_features(features);

          if !popout_init.is_empty() {
            builder = builder.initialization_script(popout_init.clone());
          }

          match builder.build() {
            Ok(popout) => NewWindowResponse::Create { window: popout },
            Err(e) => {
              log!("Failed to create popout window: {:?}", e);
              NewWindowResponse::Deny
            }
          }
        });
      }

      if config.proxy_uri.is_some() || args::get_proxy().is_some() {
        // Prefer proxy from args if available
        let proxy = args::get_proxy().unwrap_or_else(|| config.proxy_uri.unwrap_or_default().to_string());

        if !proxy.is_empty() {
          log!("Using proxy: {proxy}");
          if let Ok(url) = Url::from_str(&proxy) {
            win = win.proxy_url(url);
          } else {
            let message =
              format!("Invalid proxy URL: {proxy}");
            log!("{message}");
            // We should exit, people using proxies probably don't want to use Dorion without it

            return Err(
              std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                message,
              )
              .into(),
            );
          }
        }
      }

      let win = win.build()?;

      // Prevent race condition by loading as early as possible
      if !args::is_safemode() {
        load_extensions(&win);
      }

      app.deep_link().on_open_url({
        let handle = app.handle().clone();

        move |event| {
          if let Some(url) = event.urls().first() {
            let path = url.path();
            log!("Deep link event: {path}");

            // Only the path is taken from the link
            if let Some(win) = handle.get_webview_window("main")
              && let Ok(mut url) = Url::parse(&get_client_url())
            {
              url.set_path(path);
              win.navigate(url).unwrap_or_default();
            }
          }
        }
      });

      configure(&win);

      #[cfg(target_os = "windows")]
      window_helpers::disable_webview_keybinds(&win);

      setup_autostart(app);

      Ok(())
    })
    .build(context)
    .expect("error while building tauri application");

  app.run(move |_app_handle, event| {
    if let tauri::RunEvent::Exit = event {
      // Release the temporary
      // shortcut from inside the final event callback.
      #[cfg(target_os = "windows")]
      drop(winrt_identity_registration.take());

      // tauri spawns the restart process right after this callback
      #[cfg(target_os = "linux")]
      helpers::mark_fds_cloexec();

      log!("App exited");
    }
  });
}
