pub mod commands;
pub mod models;
pub mod protocol;

use commands::*;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            get_device_status,
            get_tracks,
            upload_track_file,
            delete_track_file,
            set_device_owner,
            get_playlists,
            create_new_playlist,
            delete_playlist_by_id,
            get_lcd_display,
            control_lcd,
            scan_local_folder,
            generate_udev_rules,
            check_driver_status,
            install_system_driver,
            get_debug_info
        ])
        .run(tauri::generate_context!())
        .expect("error while running Dell DJ Manager application");
}
