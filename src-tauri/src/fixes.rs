use crate::system::powershell;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

// SafeDiscLoader2, GPL-3.0
const VERSION_DLL: &[u8] = include_bytes!("../fixes/version.dll");
// https://github.com/zhiftyDK/fullscreen-patch
const PATCH_DLL: &[u8] = include_bytes!("../fixes/fullscreen-patch.dll");

// text inside every build of the patch, old ones too
const PATCH_MARKS: [&[u8]; 2] = [b"FullscreenPatchRunning", b"GdiStretchGameRunning"];
const INI_MARK: &[u8] = b"; Forgotten Games Launcher";

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct Fixes {
    pub safe_disc_loader: bool,
    pub fullscreen: String, // "native" or "patch"
    pub size: String,       // "auto" or like "800x600"
    pub keep_aspect: bool,
    pub skip_popup: String, // "auto", "always" or "never"
    pub log: bool,
}

impl Default for Fixes {
    fn default() -> Self {
        Fixes {
            safe_disc_loader: false,
            fullscreen: "native".into(),
            size: "auto".into(),
            keep_aspect: true,
            skip_popup: "auto".into(),
            log: false,
        }
    }
}

impl Fixes {
    // older libraries say "stretch" or "aspect"
    fn uses_patch(&self) -> bool {
        self.fullscreen != "native"
    }

    fn ini(&self) -> String {
        let (width, height) = self
            .size
            .split_once('x')
            .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
            .map_or(("auto".into(), "auto".into()), |(w, h)| (w.to_string(), h.to_string()));
        let popup = match self.skip_popup.as_str() {
            "always" => "1",
            "never" => "0",
            _ => "auto",
        };
        format!(
            "; Forgotten Games Launcher\r\n[display]\r\nwidth={width}\r\nheight={height}\r\n\
             preserve_aspect_ratio={}\r\nskip_popup={popup}\r\nlog={}\r\n",
            u8::from(self.keep_aspect),
            u8::from(self.log)
        )
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(suffix);
    name.into()
}

// Swaps our file in or out. A file the game already had is kept as .backup.
fn set_fix(path: &Path, wanted: Option<&[u8]>, is_ours: fn(&[u8]) -> bool) -> std::io::Result<()> {
    let existing = fs::read(path).ok();
    let ours = existing.as_deref().is_some_and(is_ours);
    let backup = with_suffix(path, ".backup");
    match wanted {
        Some(content) if existing.as_deref() == Some(content) => Ok(()),
        Some(content) => {
            if existing.is_some() && !ours {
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
        None if ours => {
            fs::remove_file(path)?;
            if backup.exists() {
                fs::rename(&backup, path)?;
            }
            Ok(())
        }
        None => Ok(()),
    }
}

fn is_loader(file: &[u8]) -> bool {
    file == VERSION_DLL
}

fn is_patch(file: &[u8]) -> bool {
    PATCH_MARKS.iter().any(|mark| file.windows(mark.len()).any(|part| part == *mark))
}

fn is_patch_ini(file: &[u8]) -> bool {
    file.starts_with(INI_MARK)
}

pub fn write_fixes(folder: &Path, fixes: &Fixes) -> std::io::Result<()> {
    set_fix(
        &folder.join("version.dll"),
        fixes.safe_disc_loader.then_some(VERSION_DLL),
        is_loader,
    )?;
    set_fix(&folder.join("winmm.dll"), fixes.uses_patch().then_some(PATCH_DLL), is_patch)?;
    let ini = fixes.uses_patch().then(|| fixes.ini());
    set_fix(&folder.join("winmm.ini"), ini.as_deref().map(str::as_bytes), is_patch_ini)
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
        "--apply-fixes \"{}\" {} {} {} {} {} {}",
        folder.display(),
        fixes.safe_disc_loader,
        fixes.fullscreen,
        fixes.size,
        fixes.keep_aspect,
        fixes.skip_popup,
        fixes.log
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

    fn temp(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("fgl-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn keeps_the_games_own_files() {
        let folder = temp("own");
        fs::write(folder.join("winmm.dll"), "theirs").unwrap();
        fs::write(folder.join("winmm.ini"), "their settings").unwrap();
        let mut fixes = Fixes { fullscreen: "patch".into(), ..Fixes::default() };

        write_fixes(&folder, &fixes).unwrap();
        assert_eq!(fs::read(folder.join("winmm.dll")).unwrap(), PATCH_DLL);
        fixes.fullscreen = "native".into();
        write_fixes(&folder, &fixes).unwrap();
        assert_eq!(fs::read(folder.join("winmm.dll")).unwrap(), b"theirs");
        assert_eq!(fs::read(folder.join("winmm.ini")).unwrap(), b"their settings");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn writes_the_settings_and_replaces_older_patches() {
        let folder = temp("ini");
        fs::write(folder.join("winmm.dll"), "old GdiStretchGameRunning build").unwrap();
        let fixes: Fixes =
            serde_json::from_str(r#"{"safeDiscLoader":false,"fullscreen":"stretch"}"#).unwrap();
        write_fixes(&folder, &fixes).unwrap();
        assert!(!folder.join("winmm.dll.backup").exists());
        let ini = fs::read_to_string(folder.join("winmm.ini")).unwrap();
        assert!(ini.contains("width=auto\r\nheight=auto\r\npreserve_aspect_ratio=1\r\nskip_popup=auto\r\nlog=0"));

        let custom = Fixes {
            size: "1024x768".into(),
            keep_aspect: false,
            skip_popup: "never".into(),
            log: true,
            ..fixes
        };
        write_fixes(&folder, &custom).unwrap();
        let ini = fs::read_to_string(folder.join("winmm.ini")).unwrap();
        assert!(ini.contains("width=1024\r\nheight=768\r\npreserve_aspect_ratio=0\r\nskip_popup=0\r\nlog=1"));
        assert!(is_patch(PATCH_DLL));
        fs::remove_dir_all(folder).unwrap();
    }
}
