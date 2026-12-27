use crate::system::{powershell, run_installer};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

#[derive(Default)]
struct Snapshot {
    shortcuts: HashMap<PathBuf, Option<SystemTime>>,
    folders: HashSet<PathBuf>,
}

static BEFORE: Mutex<Option<Snapshot>> = Mutex::new(None);

#[derive(Serialize, Debug)]
pub struct Candidate {
    pub name: String,
    pub exe: String,
}

#[derive(Serialize, Default)]
pub struct Detected {
    pub candidates: Vec<Candidate>,
    pub uninstall: Option<String>,
}

pub struct Shortcut {
    pub name: String,
    pub target: String,
    pub arguments: String,
}

pub fn env_path(variable: &str, rest: &str) -> Option<PathBuf> {
    std::env::var_os(variable).map(|v| PathBuf::from(v).join(rest))
}

fn walk_shortcuts(folder: &Path, depth: u32, found: &mut HashMap<PathBuf, Option<SystemTime>>) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                walk_shortcuts(&path, depth - 1, found);
            }
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
            found.insert(path, entry.metadata().and_then(|m| m.modified()).ok());
        }
    }
}

fn subfolders(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder)
        .map(|entries| entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default()
}

pub fn shortcut_files() -> HashMap<PathBuf, Option<SystemTime>> {
    let mut found = HashMap::new();
    let menus = [
        env_path("ProgramData", r"Microsoft\Windows\Start Menu"),
        env_path("APPDATA", r"Microsoft\Windows\Start Menu"),
        env_path("PUBLIC", "Desktop"),
        env_path("USERPROFILE", "Desktop"),
    ];
    for folder in menus.into_iter().flatten() {
        walk_shortcuts(&folder, 4, &mut found);
    }
    found
}

fn snapshot() -> Snapshot {
    let mut result = Snapshot { shortcuts: shortcut_files(), ..Default::default() };
    let drive = std::env::var("SystemDrive").map(|d| PathBuf::from(d + "\\")).ok();
    let programs = [env_path("ProgramFiles(x86)", ""), env_path("ProgramFiles", ""), drive];
    for root in programs.into_iter().flatten() {
        for folder in subfolders(&root) {
            if !folder.ends_with("Windows") && !folder.ends_with("Users") {
                result.folders.extend(subfolders(&folder));
            }
            result.folders.insert(folder);
        }
    }
    result
}

pub fn resolve(links: &[PathBuf]) -> Vec<Shortcut> {
    if links.is_empty() {
        return Vec::new();
    }
    let list = links.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n");
    let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8
        $shell = New-Object -ComObject WScript.Shell
        foreach ($path in $env:LINKS.Split([char]10)) {
            $link = $shell.CreateShortcut($path)
            [IO.Path]::GetFileNameWithoutExtension($path) + [char]9 + $link.TargetPath + [char]9 + $link.Arguments
        }";
    let Ok(output) = powershell(script).env("LINKS", list).output() else { return Vec::new() };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            Some(Shortcut {
                name: parts.next()?.to_string(),
                target: parts.next()?.to_string(),
                arguments: parts.next().unwrap_or("").trim().to_string(),
            })
        })
        .collect()
}

fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_lowercase()
}

pub fn is_uninstaller(name: &str, target: &str) -> bool {
    let name = name.to_lowercase();
    let file = file_name(target);
    ["uninstall", "afinstal", "fjern ", "remove ", "slet "].iter().any(|w| name.contains(w))
        || ["unins", "unvise", "uninst", "unwise"].iter().any(|w| file.starts_with(w))
}

pub fn is_extra(name: &str, target: &str) -> bool {
    let text = format!("{} {}", name, file_name(target)).to_lowercase();
    ["readme", "read me", "læs", "help", "hjælp", "manual", "website", "register", "dxsetup", "directx"]
        .iter()
        .any(|w| text.contains(w))
}

pub fn game_name(exe: &str) -> String {
    let parts: Vec<&str> = exe.split(['\\', '/']).filter(|p| !p.is_empty()).collect();
    let generic = ["bin", "game", "data", "program", "system", "win32", "exe"];
    let folders = &parts[..parts.len().saturating_sub(1)];
    folders
        .iter()
        .rev()
        .find(|f| !f.ends_with(':') && !generic.iter().any(|g| f.eq_ignore_ascii_case(g)))
        .map(|f| f.to_string())
        .unwrap_or_else(|| parts.last().unwrap_or(&"").trim_end_matches(".exe").to_string())
}

fn from_shortcuts(shortcuts: &[Shortcut]) -> Detected {
    let mut result = Detected::default();
    for link in shortcuts {
        if is_uninstaller(&link.name, &link.target) {
            result
                .uninstall
                .get_or_insert_with(|| format!("\"{}\" {}", link.target, link.arguments).trim().to_string());
            continue;
        }
        let lower = link.target.to_lowercase();
        if !lower.ends_with(".exe") || lower.contains(":\\windows\\") || is_extra(&link.name, &link.target) {
            continue;
        }
        if !result.candidates.iter().any(|c| c.exe.eq_ignore_ascii_case(&link.target)) {
            result.candidates.push(Candidate { name: game_name(&link.target), exe: link.target.clone() });
        }
    }
    result
}

fn from_folders(new: &[PathBuf]) -> Vec<Candidate> {
    let mut programs: Vec<(u64, PathBuf)> = new
        .iter()
        .flat_map(|folder| fs::read_dir(folder).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
        .filter(|p| {
            let text = p.to_string_lossy();
            !is_uninstaller("", &text) && !is_extra("", &text)
        })
        .map(|p| (p.metadata().map(|m| m.len()).unwrap_or(0), p))
        .collect();
    programs.sort_by(|a, b| b.cmp(a));
    programs.dedup_by(|a, b| a.1 == b.1);
    programs
        .into_iter()
        .map(|(_, p)| {
            let exe = p.to_string_lossy().into_owned();
            Candidate { name: game_name(&exe), exe }
        })
        .collect()
}

fn detect(before: &Snapshot) -> Detected {
    let after = snapshot();
    let links: Vec<PathBuf> = after
        .shortcuts
        .iter()
        .filter(|(path, time)| before.shortcuts.get(*path) != Some(*time))
        .map(|(path, _)| path.clone())
        .collect();
    let mut found = from_shortcuts(&resolve(&links));
    if found.candidates.is_empty() {
        let new: Vec<PathBuf> = after.folders.difference(&before.folders).cloned().collect();
        found.candidates = from_folders(&new);
    }
    found.candidates.retain(|c| Path::new(&c.exe).is_file());
    found
}

#[tauri::command]
pub async fn detect_install() -> Result<Detected, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let before = BEFORE.lock().map_err(|e| e.to_string())?;
        Ok(before.as_ref().map(detect).unwrap_or_default())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn install_game(path: String, root: String, label: String) -> Result<Detected, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let installer = PathBuf::from(path);
        if !installer.is_file() {
            return Err("The installer was not found.".to_string());
        }
        if crate::copy::cannot_run(&installer) {
            *BEFORE.lock().map_err(|e| e.to_string())? = None;
            return crate::copy::copy_game(Path::new(&root), &installer, &label);
        }
        let before = snapshot();
        run_installer(&installer)?;
        let mut found = detect(&before);
        for _ in 0..3 {
            if !found.candidates.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_secs(2));
            found = detect(&before);
        }
        *BEFORE.lock().map_err(|e| e.to_string())? = Some(before);
        if found.candidates.is_empty() {
            found = crate::find::search(&root, &label);
        }
        Ok(found)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(name: &str, target: &str, arguments: &str) -> Shortcut {
        Shortcut { name: name.into(), target: target.into(), arguments: arguments.into() }
    }

    #[test]
    fn sorts_shortcuts() {
        let found = from_shortcuts(&[
            link("Fjern Pixeline - Spil", r"C:\Windows\unvise32.exe", r"C:\P\Spil uninstal.log"),
            link("Pixeline - Spil", r"C:\Program Files (x86)\Pixeline\Pixeline - Spil\Spil.exe", ""),
            link("Læs mig", r"C:\P\readme.exe", ""),
        ]);
        assert_eq!(found.candidates.len(), 1);
        assert_eq!(found.candidates[0].name, "Pixeline - Spil");
        assert_eq!(found.uninstall.unwrap(), r#""C:\Windows\unvise32.exe" C:\P\Spil uninstal.log"#);
    }

    #[test]
    fn names_from_folders() {
        assert_eq!(game_name(r"C:\Games\My Game\bin\run.exe"), "My Game");
        assert_eq!(game_name(r"C:\run.exe"), "run");
    }
}
