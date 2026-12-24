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
