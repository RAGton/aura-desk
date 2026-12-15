//! Tauri entry point. Supports `auradesk list-capabilities` CLI subcommand
//! as well as launching the desktop window with system tray and close-to-tray.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "list-capabilities") {
        let caps = auradesk::list_capabilities();
        let json = serde_json::to_string_pretty(caps).expect("serialize capabilities");
        println!("{json}");
        return;
    }

    if let Some(early_dir) = auradesk::logging::resolve_early_data_dir() {
        auradesk::logging::init(&early_dir);
    }

    use tauri::Manager;

    match auradesk::runtime::build().build(tauri::generate_context!()) {
        Ok(app) => {
            app.run(|app_handle, event| {
                if matches!(event, tauri::RunEvent::Exit) {
                    if let Some(state) = app_handle.try_state::<auradesk::runtime::AppState>() {
                        state.nexora.shutdown_blocking();
                    }
                }
            });
        }
        Err(err) => {
            auradesk::logging::report_fatal_startup(&err.to_string());
            std::process::exit(1);
        }
    }
}
