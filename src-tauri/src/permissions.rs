use tauri_runtime_cef::{NormalizedOrigin, PermissionKind, PermissionRequest};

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
    // For RPC plugins
    PermissionKind::LoopbackNetwork => is_discord_origin(request.origin.as_ref()),
    _ => false,
  })
}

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
