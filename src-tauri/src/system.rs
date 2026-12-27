use std::collections::HashSet;
use std::path::Path;
use std::process::{Child, Command};
use std::time::Duration;
use sysinfo::{Pid, ProcessesToUpdate, System};

// no flashing console windows
pub fn powershell(script: &str) -> Command {
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

// SafeDiscLoader2 needs these, and games are 32-bit so it has to be the x86 ones
const VC_RUNTIME: [&str; 2] = ["msvcp140.dll", "vcruntime140.dll"];

fn has_vc_runtime(windows: &Path) -> bool {
    // 64-bit Windows keeps the 32-bit dlls in SysWOW64
    let wow = windows.join("SysWOW64");
    let system = if wow.is_dir() { wow } else { windows.join("System32") };
    VC_RUNTIME.iter().all(|dll| system.join(dll).is_file())
}

#[tauri::command]
pub fn missing_vc_runtime() -> bool {
    std::env::var_os("SystemRoot").is_some_and(|windows| !has_vc_runtime(Path::new(&windows)))
}

// installers like to spawn another process and quit
fn wait_for_tree(mut child: Child) {
    let mut family = HashSet::from([Pid::from_u32(child.id())]);
    let Ok(mut system) = System::new() else {
        let _ = child.wait();
        return;
    };
    let mut quiet = 0;
    while quiet < 3 {
        std::thread::sleep(Duration::from_secs(1));
        let first = matches!(child.try_wait(), Ok(None));
        system.refresh_processes(ProcessesToUpdate::All, true);
        let new: Vec<Pid> = system
            .processes()
            .iter()
            .filter(|(_, p)| p.parent().is_some_and(|parent| family.contains(&parent)))
            .map(|(pid, _)| *pid)
            .collect();
        family.extend(new);
        let others = family
            .iter()
            .any(|pid| pid.as_u32() != child.id() && system.process(*pid).is_some());
        quiet = if first || others { 0 } else { quiet + 1 };
    }
}

pub fn run_installer(exe: &Path) -> Result<(), String> {
    let folder = exe.parent().ok_or("Invalid program path")?;
    match Command::new(exe).current_dir(folder).spawn() {
        Ok(child) => {
            wait_for_tree(child);
            Ok(())
        }
        Err(e) if e.raw_os_error() == Some(740) => run_as_admin(exe, ""),
        Err(e) => Err(format!("Could not start the program: {e}")),
    }
}

// env vars so paths with weird characters are fine
pub fn run_as_admin(exe: &Path, arguments: &str) -> Result<(), String> {
    let folder = exe.parent().ok_or("Invalid program path")?;
    let status = powershell(
        "$ErrorActionPreference = 'Stop'
         $p = @{ FilePath = $env:RUN_EXE; Wait = $true; Verb = 'RunAs' }
         if ($env:RUN_DIR) { $p.WorkingDirectory = $env:RUN_DIR }
         if ($env:RUN_ARGS) { $p.ArgumentList = $env:RUN_ARGS }
         Start-Process @p",
    )
    .env("RUN_EXE", exe)
    .env("RUN_DIR", folder)
    .env("RUN_ARGS", arguments)
    .status()
    .map_err(|e| format!("Could not start the program: {e}"))?;

    if status.success() {
        Ok(())
    } else {
        Err("The program was not started. Administrator permission is needed.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_for_the_32_bit_runtime() {
        let windows = std::env::temp_dir().join(format!("fgl-vc-{}", std::process::id()));
        let (system, wow) = (windows.join("System32"), windows.join("SysWOW64"));
        std::fs::create_dir_all(&system).unwrap();
        std::fs::create_dir_all(&wow).unwrap();

        // the 64-bit ones don't count
        for dll in VC_RUNTIME {
            std::fs::write(system.join(dll), "").unwrap();
        }
        assert!(!has_vc_runtime(&windows));

        for dll in VC_RUNTIME {
            std::fs::write(wow.join(dll), "").unwrap();
        }
        assert!(has_vc_runtime(&windows));
        std::fs::remove_dir_all(windows).unwrap();
    }
}
