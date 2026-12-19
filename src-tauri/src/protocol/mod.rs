pub mod audio_file;
pub mod convert;
pub mod dell_dj;
pub mod backup;
pub mod driver_detector;
pub mod njb;
pub mod simulator;
pub mod upload;
pub mod wma;

/// Creates a `std::process::Command` that suppresses console windows on Windows
/// (`CREATE_NO_WINDOW = 0x08000000`).
pub fn hidden_command(program: &str) -> std::process::Command {
    #[allow(unused_mut)]
    let mut cmd = std::process::Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}
