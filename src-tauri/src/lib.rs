use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;
use sysinfo::{ProcessesToUpdate, System};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
use tauri::Manager;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

/// Lets the user point to an installed game.
#[tauri::command]
async fn pick_game_exe(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let picked = app
        .dialog()
        .file()
        .add_filter("Game", &["exe"])
        .blocking_pick_file();

    match picked {
        Some(file) => {
            let path = file.into_path().map_err(|e| e.to_string())?;
            Ok(Some(path.to_string_lossy().into_owned()))
        }
        None => Ok(None),
    }
}

#[derive(Deserialize)]
struct Game {
    id: String,
    releases: Vec<Release>,
}

#[derive(Deserialize)]
struct Release {
    exe: String,
    sha256: Vec<String>,
}

#[derive(Serialize)]
struct Disc {
    id: String,
    root: String,
    release: usize,
    known: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixes {
    safe_disc_loader: bool,
    fullscreen: String, // "native", "stretch" or "aspect"
}

/// The fix files are built into the launcher.
const VERSION_DLL: &[u8] = include_bytes!("../fixes/version.dll");
const STRETCH_DLL: &[u8] = include_bytes!("../fixes/winmm-stretch.dll");
const ASPECT_DLL: &[u8] = include_bytes!("../fixes/winmm-aspect.dll");

#[cfg(windows)]
fn disc_drives() -> Vec<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    const DRIVE_CDROM: u32 = 5;

    ('A'..='Z')
        .map(|letter| format!("{letter}:\\"))
        .filter(|root| {
            let wide: Vec<u16> = root.encode_utf16().chain([0]).collect();
            unsafe { GetDriveTypeW(wide.as_ptr()) == DRIVE_CDROM }
        })
        .collect()
}

#[cfg(not(windows))]
fn disc_drives() -> Vec<String> {
    Vec::new()
}

/// SHA-256 of a file. Remembered, so a disc is not read again every few seconds.
fn hash_file(path: &Path) -> Option<String> {
    static CACHE: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

    let meta = fs::metadata(path).ok()?;
    let key = format!("{}|{}|{:?}", path.display(), meta.len(), meta.modified().ok());
    let mut cache = CACHE.lock().ok()?;
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some(hash) = cache.get(&key) {
        return Some(hash.clone());
    }

    let mut hasher = Sha256::new();
    std::io::copy(&mut fs::File::open(path).ok()?, &mut hasher).ok()?;
    let hash: String = hasher.finalize().iter().map(|b| format!("{b:02X}")).collect();
    cache.insert(key, hash.clone());
    Some(hash)
}

fn match_drive(root: &str, games: &[Game]) -> Option<Disc> {
    let mut unknown = None;

    for game in games {
        for (index, release) in game.releases.iter().enumerate() {
            let exe = Path::new(root).join(&release.exe);
            if !exe.is_file() {
                continue;
            }
            let known = hash_file(&exe)
                .is_some_and(|hash| release.sha256.iter().any(|h| h.eq_ignore_ascii_case(&hash)));
            let disc = Disc { id: game.id.clone(), root: root.into(), release: index, known };
            if known {
                return Some(disc);
            }
            unknown.get_or_insert(disc);
        }
    }
    unknown
}

#[tauri::command]
async fn detect_discs(games: Vec<Game>) -> Result<Vec<Disc>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        disc_drives()
            .iter()
            .filter_map(|root| match_drive(root, &games))
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

fn search(folder: &Path, name: &str, depth: u32) -> Option<PathBuf> {
    let mut folders = Vec::new();
    for entry in fs::read_dir(folder).ok()?.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_file() && entry.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
            return Some(entry.path());
        }
        let skip = ["Windows", "Users", "$Recycle.Bin"];
        if kind.is_dir() && !skip.iter().any(|s| entry.file_name().eq_ignore_ascii_case(s)) {
            folders.push(entry.path());
        }
    }
    if depth == 0 {
        return None;
    }
    folders.iter().find_map(|f| search(f, name, depth - 1))
}

/// Returns the remembered game path, or looks in the usual install folders.
#[tauri::command]
async fn find_installed(saved: Option<String>, exe_name: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(path) = saved.filter(|p| Path::new(p).is_file()) {
            return Some(path);
        }
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\";
        [
            std::env::var("ProgramFiles(x86)").ok().map(|p| (p, 3)),
            std::env::var("ProgramFiles").ok().map(|p| (p, 3)),
            Some((drive, 2)),
        ]
        .into_iter()
        .flatten()
        .find_map(|(folder, depth)| search(Path::new(&folder), &exe_name, depth))
        .map(|p| p.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())
}

/// Puts `wanted` in place. With None, removes the file only if it is one of `ours`.
fn set_fix(path: &Path, wanted: Option<&[u8]>, ours: &[&[u8]]) -> std::io::Result<()> {
    let existing = fs::read(path).ok();
    match wanted {
        Some(content) if existing.as_deref() != Some(content) => fs::write(path, content),
        None if existing.is_some_and(|e| ours.contains(&e.as_slice())) => fs::remove_file(path),
        _ => Ok(()),
    }
}

fn write_fixes(folder: &Path, fixes: &Fixes) -> std::io::Result<()> {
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

fn apply_fixes(folder: &Path, fixes: &Fixes) -> Result<(), String> {
    match write_fixes(folder, fixes) {
        Ok(()) => Ok(()),
        // Protected folder: run the launcher once more as administrator to do it.
        Err(e) if e.kind() == ErrorKind::PermissionDenied => apply_as_admin(folder, fixes),
        Err(e) => Err(format!("Could not update the game's fixes: {e}")),
    }
}

/// PowerShell without a console window flashing up.
fn powershell() -> Command {
    let mut command = Command::new("powershell");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn apply_as_admin(folder: &Path, fixes: &Fixes) -> Result<(), String> {
    let launcher = std::env::current_exe().map_err(|e| e.to_string())?;
    let arguments = format!(
        "--apply-fixes \"{}\" {} {}",
        folder.display(),
        fixes.safe_disc_loader,
        fixes.fullscreen
    );
    let status = powershell()
        .args([
            "-NoProfile",
            "-WindowStyle",
            "Hidden",
            "-Command",
            "$ErrorActionPreference = 'Stop'; $p = Start-Process -FilePath $env:FIX_EXE -ArgumentList $env:FIX_ARGS -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
        ])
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

#[tauri::command]
async fn install_game(path: String) -> Result<(), String> {
    let installer = PathBuf::from(path);
    if !installer.is_file() {
        return Err("The installer was not found on the disc.".into());
    }
    tauri::async_runtime::spawn_blocking(move || run_and_wait(installer))
        .await
        .map_err(|e| e.to_string())?
}

/// Applies the fixes, starts the game and stays in the tray until it closes.
#[tauri::command]
async fn play_game(window: tauri::WebviewWindow, path: String, fixes: Fixes) -> Result<(), String> {
    let exe = PathBuf::from(path);
    if !exe.is_file() {
        return Err("The game file was not found.".into());
    }
    let folder = exe.parent().ok_or("Invalid game path")?.to_path_buf();
    tauri::async_runtime::spawn_blocking(move || apply_fixes(&folder, &fixes))
        .await
        .map_err(|e| e.to_string())??;

    let app = window.app_handle().clone();
    set_in_tray(&app, true);
    let result = tauri::async_runtime::spawn_blocking(move || run_game(exe))
        .await
        .map_err(|e| e.to_string());
    set_in_tray(&app, false);

    result?
}

/// Moves the launcher to the tray, or brings its window back.
fn set_in_tray(app: &tauri::AppHandle, hidden: bool) {
    let tray = app.tray_by_id("main");
    let Some(window) = app.get_webview_window("main") else { return };

    if hidden {
        // Never hide the window unless the tray icon is there to bring it back.
        if tray.is_some_and(|t| t.set_visible(true).is_ok()) {
            let _ = window.hide();
        }
    } else {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        if let Some(tray) = tray {
            let _ = tray.set_visible(false);
        }
    }
}

/// True while any program from the game's folder is running.
fn game_running(system: &mut System, folder: &Path, name: &std::ffi::OsStr) -> bool {
    system.refresh_processes(ProcessesToUpdate::All, true);
    let inside = format!("{}{}", folder.display(), std::path::MAIN_SEPARATOR).to_lowercase();

    system.processes().values().any(|process| {
        // The name also matches games running as administrator, whose path is hidden.
        process.name().eq_ignore_ascii_case(name)
            || process
                .exe()
                .is_some_and(|exe| exe.to_string_lossy().to_lowercase().starts_with(&inside))
    })
}

/// Starts the game and returns when it has really closed. Some games start a
/// second process and end the first, so waiting for the first is not enough.
fn run_game(exe: PathBuf) -> Result<(), String> {
    let folder = exe.parent().ok_or("Invalid game path")?.to_path_buf();
    let name = exe.file_name().ok_or("Invalid game path")?.to_os_string();

    let mut child = match Command::new(&exe).current_dir(&folder).spawn() {
        Ok(child) => Some(child),
        // Windows error 740: the game needs administrator rights.
        Err(e) if e.raw_os_error() == Some(740) => {
            run_as_admin(exe, folder.clone())?;
            None
        }
        Err(e) => return Err(format!("Could not start the program: {e}")),
    };

    let mut system = System::new().map_err(|e| format!("Could not watch the game: {e}"))?;
    let mut quiet = 0; // checks in a row without the game
    while quiet < 3 {
        std::thread::sleep(Duration::from_secs(1));
        let first = child.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)));
        if first || game_running(&mut system, &folder, &name) {
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    Ok(())
}

/// The tray icon is created hidden and only shown while a game is running.
fn create_tray(app: &tauri::App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open launcher", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;

    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Forgotten Games Launcher")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, .. } = event {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?.set_visible(false)
}

/// Opening from the tray keeps the icon, since the game is still running.
fn show_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn run_and_wait(exe: PathBuf) -> Result<(), String> {
    // Games expect to be started from their own folder.
    let folder = exe.parent().ok_or("Invalid game path")?.to_path_buf();

    match Command::new(&exe).current_dir(&folder).status() {
        Ok(_) => Ok(()),
        // Windows error 740: the game needs administrator rights.
        Err(e) if e.raw_os_error() == Some(740) => run_as_admin(exe, folder),
        Err(e) => Err(format!("Could not start the program: {e}")),
    }
}

fn run_as_admin(exe: PathBuf, folder: PathBuf) -> Result<(), String> {
    // Paths go in as environment variables so they are never read as script.
    let status = powershell()
        .args([
            "-NoProfile",
            "-WindowStyle",
            "Hidden",
            "-Command",
            "$ErrorActionPreference = 'Stop'; Start-Process -FilePath $env:GAME_EXE -WorkingDirectory $env:GAME_DIR -Verb RunAs -Wait",
        ])
        .env("GAME_EXE", exe)
        .env("GAME_DIR", folder)
        .status()
        .map_err(|e| format!("Could not start the program: {e}"))?;

    if status.success() {
        Ok(())
    } else {
        Err("The program was not started. Administrator permission is needed.".into())
    }
}

/// Many older games use Installer VISE, which uninstalls from a log file. The log
/// is in the game folder, or next to it and named after the game.
fn find_vise_log(folder: &Path, game_name: &str) -> Option<String> {
    let program = PathBuf::from(std::env::var_os("SystemRoot")?).join("unvise32.exe");
    let parent = folder.parent()?;
    let folder_name = folder.file_name()?.to_string_lossy();

    let log = [
        folder.join("uninstal.log"),
        parent.join(format!("{game_name} uninstal.log")),
        parent.join(format!("{folder_name} uninstal.log")),
    ]
    .into_iter()
    .find(|log| log.is_file())?;

    // unvise32 takes everything after its own name as the log path, unquoted.
    program
        .is_file()
        .then(|| format!("\"{}\" {}", program.display(), log.display()))
}

/// Finds the program that uninstalls the game in `folder`: (name, command line).
fn find_uninstaller(folder: &Path, game_name: &str) -> Option<(String, String)> {
    if let Some(command) = find_vise_log(folder, game_name) {
        return Some((game_name.to_string(), command));
    }

    // First the Start menu's own 'Fjern <game>' shortcut: some installers share one
    // registry entry between games. Otherwise Windows' list of installed programs.
    let script = r"$ErrorActionPreference = 'SilentlyContinue'
        [Console]::OutputEncoding = [Text.Encoding]::UTF8
        $menus = ($env:ProgramData + '\Microsoft\Windows\Start Menu'), ($env:APPDATA + '\Microsoft\Windows\Start Menu')
        $names = ('Fjern ' + $env:GAME_NAME), ('Uninstall ' + $env:GAME_NAME)
        $link = Get-ChildItem $menus -Recurse -Filter *.lnk | Where-Object { $names -contains $_.BaseName } | Select-Object -First 1
        if ($link) {
            $target = (New-Object -ComObject WScript.Shell).CreateShortcut($link.FullName)
            $link.BaseName
            [string][char]34 + $target.TargetPath + [char]34 + ' ' + $target.Arguments
            exit
        }
        $dir = $env:GAME_DIR.TrimEnd('\') + '\'
        $root = 'Microsoft\Windows\CurrentVersion\Uninstall\*'
        $all = Get-ItemProperty HKLM:\SOFTWARE\$root, HKLM:\SOFTWARE\WOW6432Node\$root, HKCU:\SOFTWARE\$root |
            Where-Object UninstallString
        $hit = @($all | Where-Object {
            ($_.InstallLocation + '\ ' + $_.UninstallString + ' ' + $_.DisplayIcon).IndexOf($dir, [StringComparison]::OrdinalIgnoreCase) -ge 0
        })
        if (-not $hit) { $hit = @($all | Where-Object DisplayName -eq $env:GAME_NAME) }
        if ($hit.Count -eq 1) { $hit[0].DisplayName; $hit[0].UninstallString }";

    let output = powershell()
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
        .env("GAME_DIR", folder)
        .env("GAME_NAME", game_name)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if let (Some(name), Some(command)) = (lines.next(), lines.next()) {
        return Some((name.to_string(), command.to_string()));
    }

    // Not in the list: look for an uninstaller next to the game.
    fs::read_dir(folder).ok()?.flatten().find_map(|entry| {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        (name.starts_with("unins") && name.ends_with(".exe"))
            .then(|| (game_name.to_string(), format!("\"{}\"", entry.path().display())))
    })
}

/// Splits a command line such as `C:\a b\uninst.exe -x` into program and arguments.
fn split_command(command: &str) -> (&str, &str) {
    if let Some(rest) = command.strip_prefix('"') {
        if let Some((program, args)) = rest.split_once('"') {
            return (program, args.trim());
        }
    }
    match command.to_ascii_lowercase().find(".exe") {
        Some(at) => (&command[..at + 4], command[at + 4..].trim()),
        None => (command, ""),
    }
}

fn run_uninstaller(command: &str) -> Result<(), String> {
    let (program, args) = split_command(command);
    // Uninstallers need administrator rights, so ask for them.
    let status = powershell()
        .args([
            "-NoProfile",
            "-WindowStyle",
            "Hidden",
            "-Command",
            "$ErrorActionPreference = 'Stop'; $p = @{ FilePath = $env:UN_EXE; Wait = $true; Verb = 'RunAs' }; if ($env:UN_ARGS) { $p.ArgumentList = $env:UN_ARGS }; Start-Process @p",
        ])
        .env("UN_EXE", program)
        .env("UN_ARGS", args)
        .status()
        .map_err(|e| e.to_string())?;

    if status.success() {
        Ok(())
    } else {
        Err("The uninstaller was not started.".into())
    }
}

/// Asks for confirmation and runs the uninstaller. Returns false if cancelled.
#[tauri::command]
async fn uninstall_game(app: tauri::AppHandle, path: String) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let exe = PathBuf::from(path);
        let folder = exe.parent().ok_or("Invalid game path")?;
        // Some installers put the game in "Name\Name"; use the outer folder.
        let folder = match folder.parent() {
            Some(outer) if outer.file_name() == folder.file_name() => outer,
            _ => folder,
        };
        let game_name = exe.file_stem().ok_or("Invalid game path")?.to_string_lossy();

        let Some((name, command)) = find_uninstaller(folder, &game_name) else {
            let _ = Command::new("explorer").arg("ms-settings:appsfeatures").spawn();
            return Err("No uninstaller was found. Remove the game in the Windows settings.".into());
        };

        let confirmed = app
            .dialog()
            .message(format!("Uninstall “{name}”?"))
            .title("Uninstall game")
            .buttons(MessageDialogButtons::OkCancelCustom("Uninstall".into(), "Cancel".into()))
            .blocking_show();
        if confirmed {
            run_uninstaller(&command)?;
        }
        Ok(confirmed)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// After uninstalling: removes our fix files, and the folder if nothing is left.
#[tauri::command]
async fn clean_up(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let exe = PathBuf::from(path);
        let folder = exe.parent().ok_or("Invalid game path")?;
        if exe.exists() || !folder.is_dir() {
            return Ok(());
        }
        let none = Fixes { safe_disc_loader: false, fullscreen: "native".into() };
        apply_fixes(folder, &none)?;
        let _ = fs::remove_dir(folder); // only succeeds when the folder is empty
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Administrator helper started by apply_as_admin: no window, just the files.
    let args: Vec<String> = std::env::args().collect();
    if let [_, flag, folder, safe_disc, fullscreen] = args.as_slice() {
        if flag == "--apply-fixes" {
            let fixes = Fixes {
                safe_disc_loader: safe_disc == "true",
                fullscreen: fullscreen.clone(),
            };
            let failed = write_fixes(Path::new(folder), &fixes).is_err();
            std::process::exit(failed.into());
        }
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            if let Some(window) = app.get_webview_window("main") {
                window.set_title("Forgotten Games Launcher")?;
            }
            create_tray(app)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            pick_game_exe,
            detect_discs,
            find_installed,
            install_game,
            play_game,
            uninstall_game,
            clean_up
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
