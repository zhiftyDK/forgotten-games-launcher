use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Serialize)]
pub struct Disc {
    // serial + label, so we know the disc next time
    pub id: String,
    pub root: String,
    pub label: String,
    pub installer: Option<String>,
}

#[cfg(windows)]
fn inserted() -> Vec<(String, String, u32)> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetVolumeInformationW(
            root: *const u16,
            name: *mut u16,
            name_size: u32,
            serial: *mut u32,
            max_component: *mut u32,
            flags: *mut u32,
            file_system: *mut u16,
            file_system_size: u32,
        ) -> i32;
    }
    const DRIVE_CDROM: u32 = 5;

    ('A'..='Z')
        .filter_map(|letter| {
            let root = format!("{letter}:\\");
            let wide: Vec<u16> = root.encode_utf16().chain([0]).collect();
            if unsafe { GetDriveTypeW(wide.as_ptr()) } != DRIVE_CDROM {
                return None;
            }
            let mut name = [0u16; 261];
            let mut serial = 0;
            let ok = unsafe {
                GetVolumeInformationW(
                    wide.as_ptr(),
                    name.as_mut_ptr(),
                    name.len() as u32,
                    &mut serial,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    0,
                )
            };
            let end = name.iter().position(|&c| c == 0).unwrap_or(0);
            (ok != 0).then(|| (root, String::from_utf16_lossy(&name[..end]), serial))
        })
        .collect()
}

#[cfg(not(windows))]
fn inserted() -> Vec<(String, String, u32)> {
    Vec::new()
}

fn score(relative: &str) -> Option<i32> {
    let lower = relative.to_lowercase().replace('\\', "/");
    let stem = lower.rsplit('/').next()?.strip_suffix(".exe")?;
    let never = [
        "unins", "afinstal", "fjern", "directx", "dxsetup", "acrobat", "acrord", "reader",
        "quicktime", "redist", "dotnet", "ar500", "ar505", "codec",
    ];
    if never.iter().any(|word| lower.contains(word)) {
        return None;
    }
    let depth = lower.matches('/').count() as i32;
    let name = match stem {
        "setup" | "install" | "installer" => 100,
        s if s.contains("setup") || s.contains("install") => 80,
        s if s.starts_with("inst") || s.starts_with("setu") => 60,
        _ => 0,
    };
    Some(name - depth * 10)
}

fn parse_autorun(text: &str) -> Option<String> {
    let mut in_section = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_section = line.eq_ignore_ascii_case("[autorun]");
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = key.trim().to_ascii_lowercase();
        if !in_section || (key != "open" && key != "shellexecute") {
            continue;
        }
        let value = value.trim();
        let program = match value.strip_prefix('"') {
            Some(rest) => rest.split('"').next()?,
            None => {
                let end = value.to_ascii_lowercase().find(".exe")? + 4;
                &value[..end]
            }
        };
        return Some(program.trim_start_matches(['.', '\\', '/']).replace('\\', "/"));
    }
    None
}

fn programs(root: &Path, folder: &Path, depth: u32, found: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && depth > 0 {
            programs(root, &path, depth - 1, found);
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
            if let Ok(relative) = path.strip_prefix(root) {
                found.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

// autorun is often just a menu
pub fn find_installer(root: &Path) -> Option<PathBuf> {
    let autorun = fs::read(root.join("autorun.inf"))
        .ok()
        .and_then(|bytes| parse_autorun(&String::from_utf8_lossy(&bytes)))
        .filter(|p| root.join(p).is_file() && score(p).is_some());
    if let Some(path) = autorun.as_ref().filter(|p| score(p) >= Some(60)) {
        return Some(root.join(path));
    }

    let mut found = Vec::new();
    programs(root, root, 1, &mut found);
    found.sort();
    let best = found
        .into_iter()
        .filter_map(|p| score(&p).map(|s| (s, p)))
        .filter(|(s, _)| *s >= 50)
        .max_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)))
        .map(|(_, p)| p);
    best.or(autorun).map(|p| root.join(p))
}

#[tauri::command]
pub async fn detect_discs() -> Result<Vec<Disc>, String> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static INSTALLERS: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);

    tauri::async_runtime::spawn_blocking(move || {
        let mut cache = INSTALLERS.lock().map_err(|e| e.to_string())?;
        let cache = cache.get_or_insert_with(HashMap::new);
        Ok(inserted()
            .into_iter()
            .map(|(root, label, serial)| {
                let id = format!("{serial:08X}-{label}");
                let installer = cache
                    .entry(format!("{root}{id}"))
                    .or_insert_with(|| {
                        find_installer(Path::new(&root)).map(|p| p.to_string_lossy().into_owned())
                    })
                    .clone();
                Disc { id, root, label, installer }
            })
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autorun_lines() {
        assert_eq!(parse_autorun("[AutoRun]\r\nicon=a.ico\r\nopen=Setup.exe /x"), Some("Setup.exe".into()));
        assert_eq!(parse_autorun("[autorun]\nopen=\"my dir\\go.exe\" -a"), Some("my dir/go.exe".into()));
        assert_eq!(parse_autorun("[other]\nopen=x.exe"), None);
    }

    #[test]
    fn picks_the_installer() {
        let root = std::env::temp_dir().join(format!("fgl-disc-{}", std::process::id()));
        fs::create_dir_all(root.join("DirectX")).unwrap();
        for file in ["Menu.exe", "Installer Pixeline.exe", "Afinstaller.exe", "DirectX/dxsetup.exe"] {
            fs::write(root.join(file), "").unwrap();
        }
        fs::write(root.join("autorun.inf"), "[autorun]\nopen=Menu.exe").unwrap();
        assert_eq!(find_installer(&root), Some(root.join("Installer Pixeline.exe")));
        fs::remove_file(root.join("Installer Pixeline.exe")).unwrap();
        assert_eq!(find_installer(&root), Some(root.join("Menu.exe")));
        fs::remove_dir_all(root).unwrap();
    }
}
