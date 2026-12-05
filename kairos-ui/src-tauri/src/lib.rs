//! Interface de bureau de Kairos. Toute la logique d'enregistrement est dans le moteur
//! `kairosd` ; cette application l'affiche et le pilote par l'IPC locale.

mod bridge;
mod desktop;
mod engine;
mod files;

pub fn run() {
    tauri::Builder::default()
        // En premier : une seconde interface ramène la première au lieu de s'ouvrir.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            desktop::show(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(desktop::Desktop::default())
        .manage(bridge::Bridge::default())
        .manage(files::KnownClips::default())
        .manage(engine::Supervisor::default())
        .setup(|app| {
            bridge::start(app.handle().clone());
            engine::autostart(app.handle().clone());
            desktop::setup(app.handle())?;
            Ok(())
        })
        .on_window_event(desktop::on_window_event)
        .invoke_handler(tauri::generate_handler![
            bridge::ipc_call,
            bridge::engine_connected,
            engine::engine_state,
            engine::start_engine,
            engine::stop_engine,
            engine::restart_engine,
            engine::reveal_engine_log,
            files::reveal_clip,
            files::export_clip,
            files::copy_clip,
            files::pick_folder,
            desktop::desktop_settings,
            desktop::set_desktop_settings,
            desktop::quit_app,
        ])
        .run(tauri::generate_context!())
        .expect("démarrage de l'interface Kairos");
}
