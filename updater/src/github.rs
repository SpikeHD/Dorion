use serde_json::Value;
use std::io::Read;
use std::{fmt::Display, fs, path::PathBuf};

#[derive(Debug)]
pub struct ReleaseData {
  pub tag_name: String,
  #[cfg(target_os = "windows")]
  pub digests: std::collections::HashMap<String, String>,
  pub release_names: Vec<String>,
}

pub fn get_release(user: impl AsRef<str>, repo: impl AsRef<str>) -> Result<ReleaseData, String> {
  let url = format!(
    "https://api.github.com/repos/{}/{}/releases/latest",
    user.as_ref(),
    repo.as_ref()
  );

  let text = ureq::get(&url)
    .set("User-Agent", "Dorion")
    .call()
    .map_err(|e| format!("Failed to get latest release from GitHub: {e}"))?
    .into_string()
    .map_err(|e| format!("Failed to read response text: {e}"))?;

  let release: Value =
    serde_json::from_str(&text).map_err(|e| format!("Failed to parse JSON: {e}"))?;

  let asset_array = release["assets"].as_array();

  if asset_array.is_none() {
    return Err("Failed to parse JSON: assets is not an array".to_string());
  }

  let release_names: Vec<String> = asset_array
    .unwrap()
    .iter()
    .filter_map(|asset| asset["name"].as_str().map(String::from))
    .collect();

  let tag_name = release["tag_name"]
    .as_str()
    .ok_or("Failed to parse JSON: missing tag_name")?
    .to_string();

  Ok(ReleaseData {
    tag_name,
    #[cfg(target_os = "windows")]
    digests: asset_array
      .unwrap()
      .iter()
      .filter_map(|asset| {
        Some((
          asset["name"].as_str()?.into(),
          asset["digest"].as_str()?.into(),
        ))
      })
      .collect(),
    release_names,
  })
}

pub fn download_release(
  user: impl AsRef<str> + Display,
  repo: impl AsRef<str> + Display,
  tag_name: impl AsRef<str> + Display,
  release_name: impl AsRef<str> + Display,
  path: PathBuf,
) -> PathBuf {
  let url = format!("https://github.com/{user}/{repo}/releases/download/{tag_name}/{release_name}");

  let response = ureq::get(&url).set("User-Agent", "Dorion").call().unwrap();

  let mut file_path = path.clone();
  file_path.push(release_name.as_ref());

  println!("Writing to {:?}", file_path);

  // Create_dir_all if needed
  if !file_path.parent().unwrap().exists() {
    fs::create_dir_all(file_path.parent().unwrap()).expect("Failed to create directory");
  }

  // Write the file
  let mut bytes = Vec::new();
  response
    .into_reader()
    .read_to_end(&mut bytes)
    .expect("Failed to read response bytes");

  fs::write(&file_path, bytes).expect("Failed to write file");

  // Return the path of the file
  file_path
}
