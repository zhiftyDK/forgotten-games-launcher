use crate::system::run_as_admin;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use sysinfo::{ProcessesToUpdate, System};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
use tauri::Manager;

pub fn set_in_tray(app: &tauri::AppHandle, hidden: bool) {
    let tray = app.tray_by_id("main");
    let Some(window) = app.get_webview_window("main") else { return };

    if hidden {
        // dont hide if the tray icon failed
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

fn game_running(system: &mut System, folder: &Path, name: &std::ffi::OsStr) -> bool {
    system.refresh_processes(ProcessesToUpdate::All, true);
    let inside = format!("{}{}", folder.display(), std::path::MAIN_SEPARATOR).to_lowercase();

    system.processes().values().any(|process| {
        process.name().eq_ignore_ascii_case(name)
            || process
                .exe()
                .is_some_and(|exe| exe.to_string_lossy().to_lowercase().starts_with(&inside))
    })
}

// some games restart themselves, so watch the folder too
pub fn run_game(exe: PathBuf) -> Result<(), String> {
    let folder = exe.parent().ok_or("Invalid game path")?.to_path_buf();
    let name = exe.file_name().ok_or("Invalid game path")?.to_os_string();

    let mut child = match Command::new(&exe).current_dir(&folder).spawn() {
        Ok(child) => Some(child),
        Err(e) if e.raw_os_error() == Some(740) => {
            run_as_admin(&exe, "")?;
            None
        }
        Err(e) => return Err(format!("Could not start the program: {e}")),
    };

    let mut system = System::new().map_err(|e| format!("Could not watch the game: {e}"))?;
    let mut quiet = 0;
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

pub fn create_tray(app: &tauri::App) -> tauri::Result<()> {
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

fn show_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

