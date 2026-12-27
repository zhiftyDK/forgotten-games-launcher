mod copy;
mod covers;
mod disc;
mod find;
mod fixes;
mod game;
mod install;
mod library;
mod screen;
mod system;
mod uninstall;

use std::path::{Path, PathBuf};
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;

#[tauri::command]
async fn pick_exe(app: tauri::AppHandle, folder: Option<String>) -> Result<Option<String>, String> {
    let mut dialog = app.dialog().file().add_filter("Program", &["exe"]);
    if let Some(folder) = folder.map(PathBuf::from).filter(|f| f.is_dir()) {
        dialog = dialog.set_directory(folder);
    }
    match dialog.blocking_pick_file() {
        Some(file) => {
            let path = file.into_path().map_err(|e| e.to_string())?;
            Ok(Some(path.to_string_lossy().into_owned()))
        }
        None => Ok(None),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    if let [_, flag, folder, safe_disc, fullscreen, size, aspect, popup, log] = args.as_slice() {
        if flag == "--apply-fixes" {
            let fixes = fixes::Fixes {
                safe_disc_loader: safe_disc == "true",
                fullscreen: fullscreen.clone(),
                size: size.clone(),
                keep_aspect: aspect == "true",
                skip_popup: popup.clone(),
                log: log == "true",
            };
            let failed = fixes::write_fixes(Path::new(folder), &fixes).is_err();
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
            game::create_tray(app)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            pick_exe,
            screen::list_resolutions,
            system::missing_vc_runtime,
            disc::detect_discs,
            find::find_game,
            install::install_game,
            install::detect_install,
            library::list_games,
            library::save_game,
            library::set_fixes,
            library::remove_game,
            library::play_game,
            library::uninstall_game,
            covers::search_covers,
            covers::pick_cover
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
