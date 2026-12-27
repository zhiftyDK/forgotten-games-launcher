use crate::install::{
    env_path, game_name, is_extra, is_uninstaller, resolve, shortcut_files, Candidate, Detected, Shortcut,
};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Default)]
struct Clues {
    programs: HashMap<String, Vec<u64>>,
    names: Vec<String>,
}

const COMMON: [&str; 12] = [
    "game.exe", "start.exe", "run.exe", "play.exe", "main.exe", "launcher.exe", "menu.exe",
    "autorun.exe", "projector.exe", "app.exe", "config.exe", "update.exe",
];

pub fn is_helper(file: &str) -> bool {
    ["setup", "install", "autorun", "unins", "unvise", "unwise", "dxsetup", "directx", "redist",
     "acrobat", "acrord", "quicktime", "ar500", "ar505", "dotnet", "codec"]
        .iter()
        .any(|w| file.contains(w))
}

pub fn walk(folder: &Path, depth: u32, budget: &mut u32, visit: &mut impl FnMut(&Path, u64)) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        if kind.is_dir() {
            let skip = ["windows", "users", "programdata", "$recycle.bin", "winsxs"];
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if depth > 0 && !skip.contains(&name.as_str()) {
                walk(&path, depth - 1, budget, visit);
            }
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
            visit(&path, entry.metadata().map(|m| m.len()).unwrap_or(0));
        }
    }
}

fn ini_values(path: &Path, keys: &[&str]) -> Vec<String> {
    let Ok(bytes) = fs::read(path) else { return Vec::new() };
    String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| keys.iter().any(|k| key.trim().eq_ignore_ascii_case(k)))
        .map(|(_, value)| value.trim().trim_matches('"').to_string())
        .collect()
}

fn read_disc(root: &Path, label: &str) -> Clues {
    let mut clues = Clues::default();
    walk(root, 4, &mut 20_000, &mut |path, size| {
        let file = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        if !is_helper(&file) {
            clues.programs.entry(file).or_default().push(size);
        }
    });
    clues.names.push(label.to_string());
    clues.names.extend(ini_values(&root.join("autorun.inf"), &["label"]));
    clues.names.extend(ini_values(&root.join("setup.ini"), &["appname", "product"]));
    let generic = ["data", "directx", "redist", "setup", "install", "support", "extras", "acrobat", "quicktime"];
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten().filter(|e| e.path().is_dir()) {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !generic.iter().any(|g| name.eq_ignore_ascii_case(g)) {
                clues.names.push(name);
            }
        }
    }
    clues.names.retain(|n| letters(n).len() >= 4);
    clues
}

fn letters(text: &str) -> Vec<char> {
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

fn alike(a: &str, b: &str) -> f64 {
    let (a, b) = (letters(a), letters(b));
    if a.len() < 2 || b.len() < 2 {
        return 0.0;
    }
    let mut pairs: Vec<&[char]> = b.windows(2).collect();
    let total = (a.len() - 1 + pairs.len()) as f64;
    let shared = a
        .windows(2)
        .filter(|pair| pairs.iter().position(|p| p == pair).map(|i| pairs.swap_remove(i)).is_some())
        .count();
    2.0 * shared as f64 / total
}

fn score(exe: &str, size: u64, shortcut: Option<&str>, clues: &Clues) -> f64 {
    let file = exe.rsplit(['\\', '/']).next().unwrap_or(exe).to_lowercase();
    let mut points = 0.0;
    if let Some(sizes) = clues.programs.get(&file) {
        if sizes.contains(&size) {
            points += 100.0;
        } else if !COMMON.contains(&file.as_str()) {
            points += 60.0;
        }
    }
    let folder = game_name(exe);
    let similar = clues
        .names
        .iter()
        .flat_map(|name| [alike(name, &folder), shortcut.map_or(0.0, |s| alike(name, s))])
        .fold(0.0, f64::max);
    points += 70.0 * similar;
    points
}

fn uninstaller(exe: &str, name: &str, shortcuts: &[Shortcut]) -> Option<String> {
    let folder = exe[..exe.rfind(['\\', '/'])?].to_lowercase() + "\\";
    let stem = exe.rsplit(['\\', '/']).next()?.trim_end_matches(".exe").to_string();
    shortcuts
        .iter()
        .filter(|s| is_uninstaller(&s.name, &s.target))
        .find(|s| {
            let command = format!("{} {}", s.target, s.arguments).to_lowercase();
            let rest = ["Fjern ", "Uninstall ", "Afinstaller ", "Remove "]
                .iter()
                .find_map(|w| s.name.strip_prefix(w))
                .unwrap_or(&s.name);
            command.contains(&folder)
                || rest.eq_ignore_ascii_case(&stem)
                || rest.eq_ignore_ascii_case(name)
        })
        .map(|s| format!("\"{}\" {}", s.target, s.arguments).trim().to_string())
}

fn matches(clues: &Clues, shortcuts: &[Shortcut], files: &[(String, u64)], disc: &str) -> Detected {
    let from_links = shortcuts.iter().filter_map(|s| {
        let size = fs::metadata(&s.target).map(|m| m.len()).unwrap_or(0);
        s.target.to_lowercase().ends_with(".exe").then(|| (s.target.clone(), size, Some(s.name.as_str())))
    });
    let from_files = files.iter().map(|(path, size)| (path.clone(), *size, None));

    let mut seen = HashSet::new();
    let mut found: Vec<(f64, String, Option<&str>)> = from_links
        .chain(from_files)
        .filter(|(exe, _, name)| {
            let lower = exe.to_lowercase();
            let name = name.unwrap_or("");
            !(lower.starts_with(&disc.to_lowercase())
                || lower.contains(":\\windows\\")
                || is_uninstaller(name, exe)
                || is_extra(name, exe)
                || is_helper(lower.rsplit('\\').next().unwrap_or("")))
        })
        .map(|(exe, size, name)| (score(&exe, size, name, clues), exe, name))
        .filter(|(points, _, _)| *points >= 60.0)
        .collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.retain(|(_, exe, _)| seen.insert(exe.to_lowercase()));
    found.truncate(5);

    let uninstall = found.first().and_then(|(_, exe, _)| uninstaller(exe, &game_name(exe), shortcuts));
    let candidates = found
        .into_iter()
        .map(|(_, exe, _)| Candidate { name: game_name(&exe), exe })
        .collect();
    Detected { candidates, uninstall }
}

pub fn search(root: &str, label: &str) -> Detected {
    let clues = read_disc(Path::new(root), label);
    let links: Vec<PathBuf> = shortcut_files().into_keys().collect();
    let shortcuts = resolve(&links);

    let mut files = Vec::new();
    let drive = std::env::var("SystemDrive").map(|d| PathBuf::from(d + "\\")).ok();
    let folders = [(env_path("ProgramFiles(x86)", ""), 4), (env_path("ProgramFiles", ""), 4), (drive, 3), (crate::copy::games_folder(), 4)];
    for (folder, depth) in folders {
        let Some(folder) = folder else { continue };
        walk(&folder, depth, &mut 150_000, &mut |path, size| {
            let file = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            if clues.programs.contains_key(&file) {
                files.push((path.to_string_lossy().into_owned(), size));
            }
        });
    }
    matches(&clues, &shortcuts, &files, root)
}

#[tauri::command]
pub async fn find_game(root: String, label: String) -> Result<Detected, String> {
    tauri::async_runtime::spawn_blocking(move || search(&root, &label))
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(name: &str, target: &str, arguments: &str) -> Shortcut {
        Shortcut { name: name.into(), target: target.into(), arguments: arguments.into() }
    }

    #[test]
    fn matches_by_file_and_by_name() {
        let mut clues = Clues::default();
        clues.programs.insert("spil.exe".into(), vec![10]);
        clues.names.push("SPACE_QUEST".into());
        let shortcuts = [
            link("Space Quest", r"C:\Games\Space Quest\sq.exe", ""),
            link("Other", r"C:\Games\Other\other.exe", ""),
            link("Fjern Spil", r"C:\Windows\unvise32.exe", r"C:\P\Mit\Spil uninstal.log"),
        ];
        let files = [(r"C:\P\Mit\Spil.exe".to_string(), 10)];
        let found = matches(&clues, &shortcuts, &files, "H:\\");
        let exes: Vec<&str> = found.candidates.iter().map(|c| c.exe.as_str()).collect();
        assert_eq!(exes, [r"C:\P\Mit\Spil.exe", r"C:\Games\Space Quest\sq.exe"]);
        assert!(found.uninstall.unwrap().contains("unvise32"));
    }

    #[test]
    fn a_common_file_name_is_not_enough() {
        let mut clues = Clues::default();
        clues.programs.insert("game.exe".into(), vec![10]);
        let files = [(r"C:\P\Else\game.exe".to_string(), 99)];
        assert!(matches(&clues, &[], &files, "H:\\").candidates.is_empty());
    }
}
