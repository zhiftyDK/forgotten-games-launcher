use crate::covers;
use crate::fixes::{apply_fixes, Fixes};
use crate::game::{run_game, set_in_tray};
use crate::uninstall;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::Manager;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    id: String,
    title: String,
    exe: String,
    cover: Option<String>,
    disc: Option<String>,
    uninstall: Option<String>,
    fixes: Fixes,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    #[serde(flatten)]
    game: Game,
    installed: bool,
    cover_url: Option<String>,
}

#[derive(Deserialize)]
pub struct Entry {
    id: Option<String>,
    title: String,
    exe: String,
    disc: Option<String>,
    uninstall: Option<String>,
    fixes: Fixes,
    cover: Option<covers::Choice>,
}

static LOCK: Mutex<()> = Mutex::new(());

fn data(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

fn read(folder: &Path) -> Result<Vec<Game>, String> {
    match fs::read(folder.join("library.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("library.json is damaged: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

fn change(folder: &Path, edit: impl FnOnce(&mut Vec<Game>)) -> Result<(), String> {
    let _guard = LOCK.lock().map_err(|e| e.to_string())?;
    let mut games = read(folder)?;
    edit(&mut games);
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let new = folder.join("library.new");
    let text = serde_json::to_vec_pretty(&games).map_err(|e| e.to_string())?;
    fs::write(&new, text).map_err(|e| e.to_string())?;
    fs::rename(new, folder.join("library.json")).map_err(|e| e.to_string())
}

fn find(app: &tauri::AppHandle, id: &str) -> Result<Game, String> {
    read(&data(app)?)?.into_iter().find(|g| g.id == id).ok_or("The game is not in the library.".into())
}

#[tauri::command]
pub async fn list_games(app: tauri::AppHandle) -> Result<Vec<Shown>, String> {
    let folder = data(&app)?;
    Ok(read(&folder)?
        .into_iter()
        .map(|game| Shown {
            installed: Path::new(&game.exe).is_file(),
            cover_url: game.cover.as_ref().and_then(|c| covers::data_url(&folder.join("covers").join(c))),
            game,
        })
        .collect())
}

#[tauri::command]
pub async fn save_game(app: tauri::AppHandle, entry: Entry) -> Result<String, String> {
    if entry.title.trim().is_empty() {
        return Err("Give the game a name.".into());
    }
    if !Path::new(&entry.exe).is_file() {
        return Err("Choose the game's .exe file.".into());
    }
    let folder = data(&app)?;
    let id = match entry.id {
        Some(id) => id,
        None => SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?.as_millis().to_string(),
    };
    let cover = match entry.cover {
        Some(choice) => {
            let (covers_folder, name) = (folder.join("covers"), id.clone());
            Some(
                tauri::async_runtime::spawn_blocking(move || covers::save(choice, &covers_folder, &name))
                    .await
                    .map_err(|e| e.to_string())??,
            )
        }
        None => None,
    };
    let saved = id.clone();
    change(&folder, move |games| {
        let old = games.iter().position(|g| g.id == id);
        let game = Game {
            cover: cover.or_else(|| old.and_then(|i| games[i].cover.clone())),
            id,
            title: entry.title.trim().to_string(),
            exe: entry.exe,
            disc: entry.disc,
            uninstall: entry.uninstall,
            fixes: entry.fixes,
        };
        match old {
            Some(i) => games[i] = game,
            None => games.push(game),
        }
    })?;
    Ok(saved)
}

#[tauri::command]
pub async fn set_fixes(app: tauri::AppHandle, id: String, fixes: Fixes) -> Result<(), String> {
    change(&data(&app)?, |games| {
        if let Some(game) = games.iter_mut().find(|g| g.id == id) {
            game.fixes = fixes;
        }
    })
}

#[tauri::command]
pub async fn remove_game(app: tauri::AppHandle, id: String) -> Result<(), String> {
    let folder = data(&app)?;
    if let Some(cover) = find(&app, &id)?.cover {
        let _ = fs::remove_file(folder.join("covers").join(cover));
    }
    change(&folder, |games| games.retain(|g| g.id != id))
}

#[tauri::command]
pub async fn play_game(window: tauri::WebviewWindow, id: String) -> Result<(), String> {
    let app = window.app_handle().clone();
    let game = find(&app, &id)?;
    let exe = PathBuf::from(&game.exe);
    if !exe.is_file() {
        return Err("The game file was not found.".into());
    }
    let folder = exe.parent().ok_or("Invalid game path")?.to_path_buf();
    tauri::async_runtime::spawn_blocking(move || apply_fixes(&folder, &game.fixes))
        .await
        .map_err(|e| e.to_string())??;

    set_in_tray(&app, true);
    let result = tauri::async_runtime::spawn_blocking(move || run_game(exe))
        .await
        .map_err(|e| e.to_string());
    set_in_tray(&app, false);
    result?
}

#[tauri::command]
pub async fn uninstall_game(app: tauri::AppHandle, id: String) -> Result<bool, String> {
    let game = find(&app, &id)?;
    let folder = data(&app)?;
    let dialog = app.clone();
    let gone = tauri::async_runtime::spawn_blocking(move || {
        let exe = PathBuf::from(&game.exe);
        // games we copied from the disc have no uninstaller, their folder is just deleted
        if let Some(copied) = crate::copy::copied_folder(&exe) {
            let confirmed = dialog
                .dialog()
                .message(format!("Uninstall “{}”? Saved games in its folder are deleted too.", game.title))
                .title("Uninstall game")
                .buttons(MessageDialogButtons::OkCancelCustom("Uninstall".into(), "Cancel".into()))
                .blocking_show();
            if confirmed {
                fs::remove_dir_all(&copied)
                    .map_err(|e| format!("Could not delete the game. Is it still running? ({e})"))?;
            }
            return Ok(confirmed);
        }
        let Some(command) = uninstall::command_for(&exe, game.uninstall.as_deref()) else {
            let _ = std::process::Command::new("explorer").arg("ms-settings:appsfeatures").spawn();
            return Err("No uninstaller was found. Remove the game in the Windows settings.".to_string());
        };
        let confirmed = dialog
            .dialog()
            .message(format!("Uninstall “{}”?", game.title))
            .title("Uninstall game")
            .buttons(MessageDialogButtons::OkCancelCustom("Uninstall".into(), "Cancel".into()))
            .blocking_show();
        if !confirmed {
            return Ok(false);
        }
        uninstall::run_uninstaller(&command)?;
        for _ in 0..10 {
            if !exe.exists() {
                break;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        if exe.exists() {
            return Ok(false);
        }
        if let Some(game_folder) = exe.parent().filter(|f| f.is_dir()) {
            let none = Fixes::default();
            apply_fixes(game_folder, &none)?;
            let _ = fs::remove_dir(game_folder);
        }
        Ok(true)
    })
    .await
    .map_err(|e| e.to_string())??;

    if gone {
        if let Some(cover) = find(&app, &id)?.cover {
            let _ = fs::remove_file(folder.join("covers").join(cover));
        }
        change(&folder, |games| games.retain(|g| g.id != id))?;
    }
    Ok(gone)
}
