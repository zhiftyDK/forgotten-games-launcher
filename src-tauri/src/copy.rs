//! For discs whose installer is too old to run: copy the game off the disc instead.

use crate::find::{is_helper, walk};
use crate::install::{env_path, game_name, is_extra, is_uninstaller, Candidate, Detected};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

// only folders with this file in them are ever deleted
const MARK: &str = ".copied-by-launcher";

pub fn games_folder() -> Option<PathBuf> {
    env_path("LOCALAPPDATA", "Forgotten Games")
}

#[derive(PartialEq, Debug)]
enum Kind {
    Old,   // DOS or 16-bit Windows
    New,   // 32 or 64-bit Windows
    Other, // not a program
}

fn kind(path: &Path) -> Kind {
    let read = || -> std::io::Result<Kind> {
        let mut file = fs::File::open(path)?;
        let mut header = [0u8; 64];
        file.read_exact(&mut header)?;
        if &header[..2] != b"MZ" {
            return Ok(Kind::Other);
        }
        let at = u32::from_le_bytes([header[60], header[61], header[62], header[63]]);
        let mut signature = [0u8; 4];
        file.seek(SeekFrom::Start(at.into()))?;
        let new = file.read_exact(&mut signature).is_ok() && signature == *b"PE\0\0";
        Ok(if new { Kind::New } else { Kind::Old })
    };
    read().unwrap_or(Kind::Other)
}

/// 64-bit Windows can't run 16-bit programs.
pub fn cannot_run(installer: &Path) -> bool {
    let is_64 = std::env::var_os("SystemRoot").is_some_and(|w| Path::new(&w).join("SysWOW64").is_dir());
    is_64 && kind(installer) == Kind::Old
}

// the programs on the disc that could be the game, biggest first
fn programs(disc: &Path, installer: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    walk(disc, 4, &mut 20_000, &mut |path, size| {
        let file = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let text = path.to_string_lossy();
        if path != installer
            && !is_helper(&file)
            && !is_uninstaller("", &text)
            && !is_extra("", &file)
            && kind(path) == Kind::New
        {
            found.push((size, path.to_path_buf()));
        }
    });
    found.sort_by(|a, b| b.cmp(a));
    found.into_iter().map(|(_, path)| path).collect()
}

fn folder_name(label: &str) -> String {
    let clean: String = label.chars().filter(|c| !r#"<>:"/\|?*"#.contains(*c) && !c.is_control()).collect();
    let clean = clean.trim().trim_end_matches('.').trim();
    if clean.is_empty() { "Game".into() } else { clean.into() }
}

fn copy_folder(from: &Path, to: &Path, skip: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if source == skip {
            continue;
        }
        if entry.file_type()?.is_dir() {
            copy_folder(&source, &target, skip)?;
        } else {
            fs::copy(&source, &target)?;
            // files from a disc are read-only, which games don't expect once installed
            let mut permissions = fs::metadata(&target)?.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            fs::set_permissions(&target, permissions)?;
        }
    }
    Ok(())
}

fn copy_into(games: &Path, disc: &Path, installer: &Path, label: &str) -> Result<Detected, String> {
    let programs = programs(disc, installer);
    let first = programs.first().ok_or(
        "This disc's installer is too old for this computer, and the game can't be copied from the disc.",
    )?;

    // the game's folder on the disc, or the whole disc if the game is in the root
    let inside = first.strip_prefix(disc).map_err(|e| e.to_string())?;
    let mut parts = inside.components();
    let top = parts.next().filter(|_| parts.next().is_some());
    let (source, name) = match top {
        Some(top) => (disc.join(top), folder_name(&top.as_os_str().to_string_lossy())),
        None => (disc.to_path_buf(), folder_name(label)),
    };

    // never write into a folder we didn't make
    let mut target = games.join(&name);
    let mut number = 1;
    while target.exists() && !target.join(MARK).is_file() {
        number += 1;
        target = games.join(format!("{name} ({number})"));
    }

    // an earlier copy is kept as it is, it may hold saved games
    if !target.exists() {
        let unfinished = games.join(format!("{name}.copying"));
        let _ = fs::remove_dir_all(&unfinished);
        let copied = copy_folder(&source, &unfinished, installer)
            .and_then(|()| fs::write(unfinished.join(MARK), ""))
            .and_then(|()| fs::rename(&unfinished, &target));
        if let Err(e) = copied {
            let _ = fs::remove_dir_all(&unfinished);
            return Err(format!("Could not copy the game from the disc: {e}"));
        }
    }

    let candidates: Vec<Candidate> = programs
        .iter()
        .filter_map(|program| program.strip_prefix(&source).ok())
        .map(|rest| target.join(rest))
        .filter(|exe| exe.is_file())
        .map(|exe| {
            let exe = exe.to_string_lossy().into_owned();
            Candidate { name: game_name(&exe), exe }
        })
        .collect();
    Ok(Detected { candidates, uninstall: None })
}

pub fn copy_game(disc: &Path, installer: &Path, label: &str) -> Result<Detected, String> {
    let games = games_folder().ok_or("Could not find the folder for games.")?;
    copy_into(&games, disc, installer, label)
}

fn copied_in(games: &Path, exe: &Path) -> Option<PathBuf> {
    let name = exe.strip_prefix(games).ok()?.components().next()?;
    let folder = games.join(name);
    folder.join(MARK).is_file().then_some(folder)
}

/// The folder to delete, when this game was copied here by us.
pub fn copied_folder(exe: &Path) -> Option<PathBuf> {
    copied_in(&games_folder()?, exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(new: bool) -> Vec<u8> {
        let mut file = vec![0u8; 80];
        file[..2].copy_from_slice(b"MZ");
        file[60] = 64;
        file[64..68].copy_from_slice(if new { b"PE\0\0" } else { b"NE\0\0" });
        file
    }

    #[test]
    fn copies_the_game_folder_and_only_removes_its_own() {
        let base = std::env::temp_dir().join(format!("fgl-copy-{}", std::process::id()));
        let (disc, games) = (base.join("disc"), base.join("games"));
        let installer = disc.join("install.exe");
        fs::create_dir_all(disc.join("My Game/Menu")).unwrap();
        fs::write(&installer, program(false)).unwrap();
        fs::write(disc.join("Read Me.txt"), "hi").unwrap();
        fs::write(disc.join("My Game/My Game.exe"), program(true)).unwrap();
        fs::write(disc.join("My Game/Menu/Menu.dxr"), "menu").unwrap();
        let locked = disc.join("My Game/Menu/Menu.dxr");
        let mut permissions = fs::metadata(&locked).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&locked, permissions).unwrap();
        assert_eq!(kind(&installer), Kind::Old);

        let found = copy_into(&games, &disc, &installer, "DISC").unwrap();
        let exe = games.join("My Game").join("My Game.exe");
        assert_eq!(found.candidates.len(), 1);
        assert_eq!(Path::new(&found.candidates[0].exe), exe);
        let menu = games.join("My Game/Menu/Menu.dxr");
        assert!(!fs::metadata(&menu).unwrap().permissions().readonly());
        assert!(!games.join("My Game/Read Me.txt").exists());

        // saved games survive installing again
        fs::write(games.join("My Game/save.dat"), "save").unwrap();
        copy_into(&games, &disc, &installer, "DISC").unwrap();
        assert!(games.join("My Game/save.dat").is_file());

        assert_eq!(copied_in(&games, &exe), Some(games.join("My Game")));
        assert_eq!(copied_in(&games, &disc.join("My Game/My Game.exe")), None);
        fs::remove_file(games.join("My Game").join(MARK)).unwrap();
        assert_eq!(copied_in(&games, &exe), None);
        // someone else's folder with that name is left alone
        copy_into(&games, &disc, &installer, "DISC").unwrap();
        assert!(games.join("My Game (2)/My Game.exe").is_file());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn says_so_when_there_is_nothing_to_copy() {
        let disc = std::env::temp_dir().join(format!("fgl-packed-{}", std::process::id()));
        fs::create_dir_all(&disc).unwrap();
        fs::write(disc.join("install.exe"), program(false)).unwrap();
        assert!(copy_into(&disc.join("games"), &disc, &disc.join("install.exe"), "X").is_err());
        fs::remove_dir_all(disc).unwrap();
    }
}
