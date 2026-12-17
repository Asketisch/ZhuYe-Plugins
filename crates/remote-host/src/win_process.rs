//! Windows 子进程无控制台窗口辅助（注入 `CREATE_NO_WINDOW` 防闪黑窗）。

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 为 `std::process::Command` 在 Windows 注入 `CREATE_NO_WINDOW`。
pub fn apply_windows_no_window_std(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// 为 `tokio::process::Command` 在 Windows 注入 `CREATE_NO_WINDOW`。
pub fn apply_windows_no_window_tokio(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    #[cfg(not(windows))]
    let _ = cmd;
}
