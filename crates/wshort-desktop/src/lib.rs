#![forbid(unsafe_code)]

mod confirm;
mod rpc;

use std::sync::Arc;

use tauri::Manager;
use wshort_api::methods::ApiContext;

pub struct AppState {
    pub ctx: Arc<ApiContext>,
    pub confirm: confirm::ConfirmStore,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if let Err(error) = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .setup(|app| {
            let ctx = rpc::build_context();
            app.manage(AppState {
                ctx: Arc::new(ctx),
                confirm: confirm::ConfirmStore::new(),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![rpc::rpc_call])
        .run(tauri::generate_context!())
    {
        eprintln!("error while running wshort desktop: {error}");
        std::process::exit(1);
    }
}
