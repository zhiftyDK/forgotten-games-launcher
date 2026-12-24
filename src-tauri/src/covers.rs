use base64::Engine;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::time::Duration;
use tauri_plugin_dialog::DialogExt;

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36";
const MAX_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Serialize, Debug, PartialEq)]
pub struct Found {
    thumb: String,
    full: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Choice {
    Web { full: String, thumb: String },
    File { path: String },
}

fn get(url: &str) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("Not a web address".into());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    agent
        .get(url)
        .header("User-Agent", USER_AGENT)
        .header("Accept-Language", "en-US,en;q=0.8")
        .call()
        .and_then(|mut r| r.body_mut().with_config().limit(MAX_BYTES).read_to_vec())
        .map_err(|e| e.to_string())
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn parse(html: &str) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    for part in html.split(" m=\"").skip(1) {
        let Some(value) = part.split('"').next() else { continue };
        let json = value.replace("&quot;", "\"").replace("&amp;", "&");
        let Ok(data) = serde_json::from_str::<serde_json::Value>(&json) else { continue };
        let (Some(full), Some(thumb)) = (data["murl"].as_str(), data["turl"].as_str()) else {
            continue;
        };
        if found.iter().all(|f| f.full != full) {
            found.push(Found { full: full.into(), thumb: thumb.into() });
        }
        if found.len() == 10 {
            break;
        }
    }
    found
}

#[tauri::command]
pub async fn search_covers(name: String) -> Result<Vec<Found>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let url = format!(
            "https://www.bing.com/images/search?q={}&qft=+filterui:aspect-tall&adlt=strict&form=HDRSC2",
            encode(&format!("{name} game cover"))
        );
        Ok(parse(&String::from_utf8_lossy(&get(&url)?)))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn kind(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    match bytes {
        [0xFF, 0xD8, 0xFF, ..] => Some(("jpg", "image/jpeg")),
        [0x89, b'P', b'N', b'G', ..] => Some(("png", "image/png")),
        [b'G', b'I', b'F', b'8', ..] => Some(("gif", "image/gif")),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => {
            Some(("webp", "image/webp"))
        }
        _ => None,
    }
}

pub fn data_url(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let (_, mime) = kind(&bytes)?;
    let text = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:{mime};base64,{text}"))
}

pub fn save(choice: Choice, folder: &Path, id: &str) -> Result<String, String> {
    let bytes = match choice {
        // some sites block the full image
        Choice::Web { full, thumb } => match get(&full) {
            Ok(bytes) if kind(&bytes).is_some() => bytes,
            _ => get(&thumb)?,
        },
        Choice::File { path } => fs::read(path).map_err(|e| e.to_string())?,
    };
    let (extension, _) = kind(&bytes).ok_or("That picture could not be used. Pick another.")?;
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let name = format!("{id}.{extension}");
    fs::write(folder.join(&name), bytes).map_err(|e| e.to_string())?;
    Ok(name)
}

#[derive(Serialize)]
pub struct Picture {
    path: String,
    preview: String,
}

#[tauri::command]
pub async fn pick_cover(app: tauri::AppHandle) -> Result<Option<Picture>, String> {
    let filter = ["jpg", "jpeg", "png", "gif", "webp"];
    let Some(file) = app.dialog().file().add_filter("Picture", &filter).blocking_pick_file() else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|e| e.to_string())?;
    let preview = data_url(&path).ok_or("That file is not a picture.")?;
    Ok(Some(Picture { path: path.to_string_lossy().into_owned(), preview }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_results() {
        let html = r#"<a class="iusc" m="{&quot;murl&quot;:&quot;https://a/x.jpg?a=1&amp;b=2&quot;,&quot;turl&quot;:&quot;https://t/1&quot;}" href="x">"#;
        assert_eq!(
            parse(html),
            vec![Found { full: "https://a/x.jpg?a=1&b=2".into(), thumb: "https://t/1".into() }]
        );
        assert_eq!(encode("Læs & spil"), "L%C3%A6s%20%26%20spil");
    }
}
