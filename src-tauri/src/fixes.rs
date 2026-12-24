use crate::system::powershell;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

// SafeDiscLoader2, GPL-3.0
const VERSION_DLL: &[u8] = include_bytes!("../fixes/version.dll");
const STRETCH_DLL: &[u8] = include_bytes!("../fixes/winmm-stretch.dll");
const ASPECT_DLL: &[u8] = include_bytes!("../fixes/winmm-aspect.dll");

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Fixes {
    pub safe_disc_loader: bool,
    pub fullscreen: String,
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(suffix);
    name.into()
}

fn set_fix(path: &Path, wanted: Option<&[u8]>, ours: &[&[u8]]) -> std::io::Result<()> {
    let existing = fs::read(path).ok();
    let is_ours = existing.as_deref().is_some_and(|e| ours.contains(&e));
    let backup = with_suffix(path, ".backup");
    match wanted {
        Some(content) if existing.as_deref() == Some(content) => Ok(()),
        Some(content) => {
            if existing.is_some() && !is_ours {
                if backup.exists() {
                    return Err(std::io::Error::other(format!(
                        "{} already exists",
                        backup.display()
                    )));
                }
                fs::rename(path, &backup)?;
            }
            fs::write(path, content)
        }
        None if is_ours => {
            fs::remove_file(path)?;
            if backup.exists() {
                fs::rename(&backup, path)?;
            }
            Ok(())
        }
        None => Ok(()),
    }
}

pub fn write_fixes(folder: &Path, fixes: &Fixes) -> std::io::Result<()> {
    set_fix(
        &folder.join("version.dll"),
        fixes.safe_disc_loader.then_some(VERSION_DLL),
        &[VERSION_DLL],
    )?;

    let fullscreen = match fixes.fullscreen.as_str() {
        "stretch" => Some(STRETCH_DLL),
        "aspect" => Some(ASPECT_DLL),
        _ => None,
    };
    set_fix(&folder.join("winmm.dll"), fullscreen, &[STRETCH_DLL, ASPECT_DLL])
}

pub fn apply_fixes(folder: &Path, fixes: &Fixes) -> Result<(), String> {
    match write_fixes(folder, fixes) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::PermissionDenied => apply_as_admin(folder, fixes),
        Err(e) => Err(format!("Could not update the game's fixes: {e}")),
    }
}

fn apply_as_admin(folder: &Path, fixes: &Fixes) -> Result<(), String> {
    let launcher = std::env::current_exe().map_err(|e| e.to_string())?;
    let arguments = format!(
        "--apply-fixes \"{}\" {} {}",
        folder.display(),
        fixes.safe_disc_loader,
        fixes.fullscreen
    );
    let status = powershell(
        "$ErrorActionPreference = 'Stop'
         $p = Start-Process -FilePath $env:FIX_EXE -ArgumentList $env:FIX_ARGS -Verb RunAs -Wait -PassThru
         exit $p.ExitCode",
    )
    .env("FIX_EXE", launcher)
    .env("FIX_ARGS", arguments)
    .status()
    .map_err(|e| e.to_string())?;

    if status.success() {
        Ok(())
    } else {
        Err("Could not update the game's fixes. Administrator permission is needed.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_games_own_file() {
        let folder = std::env::temp_dir().join(format!("fgl-fix-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let dll = folder.join("winmm.dll");
        fs::write(&dll, "theirs").unwrap();
        let ours: &[&[u8]] = &[b"one", b"two"];

        set_fix(&dll, None, ours).unwrap();
        assert_eq!(fs::read(&dll).unwrap(), b"theirs");
        set_fix(&dll, Some(b"one"), ours).unwrap();
        set_fix(&dll, Some(b"two"), ours).unwrap();
        assert_eq!(fs::read(&dll).unwrap(), b"two");
        set_fix(&dll, None, ours).unwrap();
        assert_eq!(fs::read(&dll).unwrap(), b"theirs");
        fs::remove_dir_all(folder).unwrap();
    }
}
