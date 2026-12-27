#[cfg(windows)]
fn modes() -> Vec<(u32, u32)> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumDisplaySettingsW(device: *const u16, index: u32, mode: *mut u32) -> i32;
    }
    // a DEVMODEW is 220 bytes: dmSize sits at byte 68, width at 172, height at 176
    let mut mode = [0u32; 55];
    mode[17] = 220;
    (0..)
        .map_while(|index| {
            let ok = unsafe { EnumDisplaySettingsW(std::ptr::null(), index, mode.as_mut_ptr()) };
            (ok != 0).then(|| (mode[43], mode[44]))
        })
        .collect()
}

#[cfg(not(windows))]
fn modes() -> Vec<(u32, u32)> {
    Vec::new()
}

// whatever the main screen can actually switch to
#[tauri::command]
pub async fn list_resolutions() -> Vec<String> {
    let mut list = modes();
    list.retain(|&(width, height)| width >= 640 && height >= 480);
    list.sort();
    list.dedup();
    list.into_iter().map(|(w, h)| format!("{w}x{h}")).collect()
}
