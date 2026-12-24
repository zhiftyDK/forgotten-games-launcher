use crate::system::{powershell, run_as_admin};
use std::fs;
use std::path::{Path, PathBuf};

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

    // unvise32 wants the log path unquoted
    program
        .is_file()
        .then(|| format!("\"{}\" {}", program.display(), log.display()))
}

pub fn find_uninstaller(folder: &Path, game_name: &str) -> Option<(String, String)> {
    if let Some(command) = find_vise_log(folder, game_name) {
        return Some((game_name.to_string(), command));
    }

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

    let output = powershell(script)
        .env("GAME_DIR", folder)
        .env("GAME_NAME", game_name)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if let (Some(name), Some(command)) = (lines.next(), lines.next()) {
        return Some((name.to_string(), command.to_string()));
    }

    fs::read_dir(folder).ok()?.flatten().find_map(|entry| {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        (name.starts_with("unins") && name.ends_with(".exe"))
            .then(|| (game_name.to_string(), format!("\"{}\"", entry.path().display())))
    })
}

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

pub fn run_uninstaller(command: &str) -> Result<(), String> {
    let (program, args) = split_command(command);
    run_as_admin(&PathBuf::from(program), args)
}

pub fn command_for(exe: &Path, saved: Option<&str>) -> Option<String> {
    if let Some(command) = saved.filter(|c| Path::new(split_command(c).0).is_file()) {
        return Some(command.to_string());
    }
    let mut folder = exe.parent()?;
    // some games end up in Name\Name
    if let Some(outer) = folder.parent().filter(|o| o.file_name() == folder.file_name()) {
        folder = outer;
    }
    let game_name = exe.file_stem()?.to_string_lossy();
    find_uninstaller(folder, &game_name).map(|(_, command)| command)
}
