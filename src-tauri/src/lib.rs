pub mod commands;
pub mod config;
pub mod env;
pub mod error;
pub mod firefox;
pub mod net;
pub mod paths;
pub mod proc;
pub mod queue;
pub mod ytdlp;

use tauri::Manager;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let state = commands::build_state(app.handle());
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::set_settings,
            commands::pick_folder,
            commands::env_scan,
            commands::env_install,
            commands::env_cancel_install,
            commands::env_import_local,
            commands::mirrors_test,
            commands::ytdlp_check_update,
            commands::env_selftest,
            commands::firefox_status,
            commands::firefox_open_login,
            commands::firefox_refresh_cookies,
            commands::parse_url,
            commands::parse_playlist,
            commands::enqueue_download,
            commands::enqueue_batch,
            commands::queue_list,
            commands::queue_cancel,
            commands::queue_retry,
            commands::queue_remove,
            commands::queue_clear_finished,
            commands::reveal_download,
            commands::open_download,
            commands::open_download_dir,
            commands::open_url,
        ])
        .run(tauri::generate_context!())
        .expect("error while running yt-dlp-desktop");
}
