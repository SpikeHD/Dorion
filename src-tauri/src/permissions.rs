use tauri_runtime_cef::{NormalizedOrigin, PermissionKind, PermissionRequest};

/// Decides a CEF permission request. Only the main webview gets anything, and a
/// request is allowed only if every permission it asks for is allowed.
pub fn is_allowed(request: &PermissionRequest) -> bool {
  if request.webview_label != "main" {
    return false;
  }

  request.kinds.iter().all(|kind| match kind {
    PermissionKind::Microphone
    | PermissionKind::Camera
    | PermissionKind::CameraPanTiltZoom
    | PermissionKind::ScreenCapture
    | PermissionKind::CapturedSurfaceControl
    | PermissionKind::Notifications => true,
    // RPC plugins (arRPC, shelteRPC) connect from the Discord page to the RPC
    // server on ws://127.0.0.1, which Chromium 147+ gates behind the Local
    // Network Access "loopback-network" permission. "local-network" (LAN)
    // stays denied.
    PermissionKind::LoopbackNetwork => is_discord_origin(request.origin.as_ref()),
    _ => false,
  })
}

/// The exact origins Dorion loads Discord from (see `util::url::get_client_url`).
fn is_discord_origin(origin: Option<&NormalizedOrigin>) -> bool {
  origin.is_some_and(|origin| {
    origin.scheme == "https"
      && origin.port == Some(443)
      && matches!(
        origin.host.as_str(),
        "discord.com" | "ptb.discord.com" | "canary.discord.com"
      )
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use tauri_runtime_cef::RequestSource;

  fn request(label: &str, origin: &str, kinds: &[PermissionKind]) -> PermissionRequest {
    PermissionRequest {
      id: 0,
      webview_label: label.to_string(),
      origin: NormalizedOrigin::parse(origin),
      raw_origin: origin.to_string(),
      kinds: kinds.to_vec(),
      is_main_frame: None,
      source: RequestSource::Prompt,
    }
  }

  #[test]
  fn loopback_is_allowed_for_discord_in_main() {
    for origin in [
      "https://discord.com/",
      "https://ptb.discord.com/",
      "https://canary.discord.com/",
    ] {
      let req = request("main", origin, &[PermissionKind::LoopbackNetwork]);
      assert!(is_allowed(&req), "{origin}");
    }
  }

  #[test]
  fn loopback_is_denied_for_other_origins() {
    for origin in [
      "https://example.com/",
      "http://discord.com/",
      "https://discord.com:8443/",
      "https://www.discord.com/",
      "https://discord.com.example.com/",
      "https://discordapp.com/",
      "https://localhost/",
      "null",
      "",
    ] {
      let req = request("main", origin, &[PermissionKind::LoopbackNetwork]);
      assert!(!is_allowed(&req), "{origin}");
    }
  }

  #[test]
  fn loopback_is_denied_outside_main() {
    let req = request(
      "other",
      "https://discord.com/",
      &[PermissionKind::LoopbackNetwork],
    );
    assert!(!is_allowed(&req));
  }

  #[test]
  fn local_network_stays_denied() {
    let req = request(
      "main",
      "https://discord.com/",
      &[PermissionKind::LocalNetwork],
    );
    assert!(!is_allowed(&req));
  }

  #[test]
  fn a_request_mixing_in_a_denied_kind_is_denied() {
    for other in [
      PermissionKind::LocalNetwork,
      PermissionKind::Geolocation,
      PermissionKind::Unknown(1 << 31),
    ] {
      let req = request(
        "main",
        "https://discord.com/",
        &[PermissionKind::LoopbackNetwork, other],
      );
      assert!(!is_allowed(&req), "{other}");
    }
  }

  #[test]
  fn media_and_notifications_are_unchanged() {
    let req = request(
      "main",
      "https://example.com/",
      &[PermissionKind::Microphone, PermissionKind::Notifications],
    );
    assert!(is_allowed(&req));
    let req = request("other", "https://discord.com/", &[PermissionKind::Camera]);
    assert!(!is_allowed(&req));
  }
}
