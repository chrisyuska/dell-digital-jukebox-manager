pub mod commands;
pub mod models;
pub mod protocol;

use commands::*;
use tauri::Manager;

/// Preferred window size (logical pixels); the main view needs ~1300px wide to fit the
/// hardware panel beside the track table without horizontal scrolling.
const PREFERRED_WIDTH: f64 = 1440.0;
const PREFERRED_HEIGHT: f64 = 940.0;

/// Grow the window toward the preferred size, capped to the monitor's usable area,
/// then show it (it starts hidden so it doesn't flash at the small default size).
fn size_main_window(window: &tauri::WebviewWindow) {
    if let Ok(Some(monitor)) = window.current_monitor() {
        let scale = monitor.scale_factor();
        let work = monitor.work_area().size;
        let avail_w = work.width as f64 / scale;
        let avail_h = work.height as f64 / scale;
        let width = PREFERRED_WIDTH.min(avail_w * 0.92);
        let height = PREFERRED_HEIGHT.min(avail_h * 0.90);
        // Never shrink below the configured default
        if let Ok(current) = window.inner_size() {
            let cur_w = current.width as f64 / scale;
            let cur_h = current.height as f64 / scale;
            let _ = window.set_size(tauri::LogicalSize::new(width.max(cur_w), height.max(cur_h)));
            let _ = window.center();
        }
    }
    let _ = window.show();
}

/// Grow the window so the page's content fits without a vertical scrollbar, capped to the
/// monitor's usable area. The page measures itself once it's laid out and asks for this.
#[tauri::command]
fn fit_window_to_content(window: tauri::WebviewWindow, content_height: f64) {
    let (Ok(Some(monitor)), Ok(inner), Ok(outer)) = (window.current_monitor(), window.inner_size(), window.outer_size()) else {
        return;
    };
    let scale = monitor.scale_factor();
    let cur_w = inner.width as f64 / scale;
    let cur_h = inner.height as f64 / scale;
    // Title bar and borders take up part of the usable area too
    let frame_h = outer.height.saturating_sub(inner.height) as f64 / scale;
    let avail_h = monitor.work_area().size.height as f64 / scale - frame_h;
    let height = content_height.ceil().min(avail_h);
    if height > cur_h {
        let _ = window.set_size(tauri::LogicalSize::new(cur_w, height));
        let _ = window.center();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // Every window starts hidden ("visible": false), so each must be shown here
            for window in app.webview_windows().values() {
                size_main_window(window);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            fit_window_to_content,
            get_device_status,
            get_tracks,
            delete_track_file,
            update_track_tags,
            set_device_owner,
            get_playlists,
            create_new_playlist,
            delete_playlist_by_id,
            set_playlist_tracks,
            get_lcd_display,
            control_lcd,
            generate_udev_rules,
            check_driver_status,
            install_system_driver,
            get_app_version,
            edit_playlist,
            open_releases_page,
            get_debug_info,
            get_track_audio,
            get_track_audio_progress,
            default_backup_folder,
            pick_folder,
            start_backup,
            get_backup_status,
            cancel_backup,
            open_folder,
            pick_song_files,
            pick_song_folders,
            scan_songs,
            start_upload,
            get_upload_status,
            get_uploaded_tracks,
            cancel_upload
        ])
        .build(tauri::generate_context!())
        .expect("error while running Dell DJ Manager application")
        .run(|_app, event| {
            // Undock the player on the way out (the session otherwise ends with the process,
            // without telling the player)
            if let tauri::RunEvent::Exit = event {
                protocol::njb::close_session(std::time::Duration::from_secs(3));
            }
        });
}
