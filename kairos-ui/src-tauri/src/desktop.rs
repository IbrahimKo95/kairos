//! Kairos dans Windows : icône dans la zone de notification, fermeture de la fenêtre, lancement
//! au démarrage de la session et instance unique.
//!
//! - Fermer la fenêtre la cache près de l'horloge (réglage « réduire dans la zone de
//!   notification », actif par défaut) : le moteur continue d'enregistrer. Sinon, fermer quitte
//!   Kairos et arrête le moteur.
//! - « Quitter Kairos » (menu de l'icône) arrête toujours le moteur puis l'application.
//! - Lancé avec Windows, Kairos démarre caché (`--hidden`) : seule l'icône apparaît.
//! - Une seule interface à la fois : relancer Kairos ramène la fenêtre existante.
//!
//! Réglages de l'application dans `app.json`, à côté des données du moteur. Le lancement avec
//! Windows est lu et écrit directement dans le registre (clé `Run` de l'utilisateur).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Runtime, State, Window, WindowEvent};

use crate::bridge::{self, BridgeError};
use crate::engine;

/// Argument donné par Windows au démarrage de la session : pas de fenêtre, seulement l'icône.
pub const HIDDEN_FLAG: &str = "--hidden";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct AppSettings {
    close_to_tray: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            close_to_tray: true,
        }
    }
}

#[derive(Default)]
pub struct Desktop {
    settings: Mutex<AppSettings>,
    quitting: AtomicBool,
}

/// Ce que l'interface affiche dans Réglages et la présentation.
#[derive(Debug, Clone, Serialize)]
pub struct DesktopSettings {
    close_to_tray: bool,
    open_at_login: bool,
    /// Faux en développement : on n'inscrit pas un exécutable de `target/debug` au démarrage.
    can_open_at_login: bool,
}

#[derive(Debug, Deserialize)]
pub struct DesktopChange {
    close_to_tray: Option<bool>,
    open_at_login: Option<bool>,
}

fn settings_path(app: &AppHandle) -> PathBuf {
    engine::data_dir(app).join("app.json")
}

fn load(app: &AppHandle) -> AppSettings {
    std::fs::read(settings_path(app))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save(app: &AppHandle, settings: &AppSettings) -> Result<(), BridgeError> {
    let path = settings_path(app);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| BridgeError::new("io", e.to_string()))?;
    }
    let json = serde_json::to_vec_pretty(settings).unwrap_or_default();
    std::fs::write(&path, json).map_err(|e| BridgeError::new("io", e.to_string()))
}

fn view(desktop: &Desktop) -> DesktopSettings {
    let close_to_tray = desktop
        .settings
        .lock()
        .map(|s| s.close_to_tray)
        .unwrap_or(true);
    DesktopSettings {
        close_to_tray,
        open_at_login: login::enabled(),
        can_open_at_login: login::available(),
    }
}

/// Mise en place, depuis `setup` : réglages, icône, fenêtre montrée ou non.
pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let desktop = app.state::<Desktop>();
    if let Ok(mut s) = desktop.settings.lock() {
        *s = load(app);
    }
    // L'exécutable a pu changer de place (mise à jour) : l'inscription suit.
    if login::available() && login::enabled() {
        let _ = login::set(true);
    }
    tray(app)?;
    let hidden = std::env::args().any(|a| a == HIDDEN_FLAG);
    if !hidden {
        show(app);
    }
    Ok(())
}

/// Ramène la fenêtre au premier plan.
pub fn show<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Arrête le moteur puis l'application.
pub fn quit(app: &AppHandle) {
    let desktop = app.state::<Desktop>();
    if desktop.quitting.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        engine::shutdown(&app).await;
        app.exit(0);
    });
}

fn tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Ouvrir Kairos", true, None::<&str>)?;
    let clip = MenuItem::with_id(app, "clip", "Garder un clip", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quitter Kairos", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &clip, &separator, &quit_item])?;
    let mut builder = TrayIconBuilder::with_id("kairos")
        .tooltip("Kairos — enregistre tes meilleurs moments")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show(app),
            "clip" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = bridge::request(&app, "clip.save", None).await;
                });
            }
            "quit" => quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

/// Fermeture de la fenêtre principale : cachée près de l'horloge, ou Kairos quitte.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    if window.label() != "main" {
        return;
    }
    let app = window.app_handle();
    let desktop = app.state::<Desktop>();
    if desktop.quitting.load(Ordering::SeqCst) {
        return;
    }
    api.prevent_close();
    let to_tray = desktop
        .settings
        .lock()
        .map(|s| s.close_to_tray)
        .unwrap_or(true);
    if to_tray {
        let _ = window.hide();
    } else {
        quit(app);
    }
}

#[tauri::command]
pub fn desktop_settings(desktop: State<'_, Desktop>) -> DesktopSettings {
    view(&desktop)
}

#[tauri::command]
pub fn set_desktop_settings(
    app: AppHandle,
    desktop: State<'_, Desktop>,
    change: DesktopChange,
) -> Result<DesktopSettings, BridgeError> {
    if let Some(on) = change.close_to_tray {
        let next = {
            let mut s = desktop
                .settings
                .lock()
                .map_err(|_| BridgeError::new("io", "réglages indisponibles"))?;
            s.close_to_tray = on;
            s.clone()
        };
        save(&app, &next)?;
    }
    if let Some(on) = change.open_at_login {
        if !login::available() {
            return Err(BridgeError::new(
                "unavailable",
                "disponible dans la version installée de Kairos",
            ));
        }
        login::set(on).map_err(|e| BridgeError::new("io", e))?;
    }
    Ok(view(&desktop))
}

/// Quitte Kairos (moteur compris), depuis l'interface.
#[tauri::command]
pub fn quit_app(app: AppHandle) {
    quit(&app);
}

/// Inscription au démarrage de la session Windows (`HKCU\…\Run`).
#[cfg(windows)]
mod login {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
    };

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE: &str = "Kairos";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn available() -> bool {
        !cfg!(debug_assertions)
    }

    pub fn enabled() -> bool {
        let (key, value) = (wide(RUN_KEY), wide(VALUE));
        let mut size = 0u32;
        // SAFETY : chaînes terminées par un zéro ; on ne demande que la taille de la valeur.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            )
        };
        status == ERROR_SUCCESS
    }

    pub fn set(on: bool) -> Result<(), String> {
        let (key, value) = (wide(RUN_KEY), wide(VALUE));
        if !on {
            // SAFETY : chaînes terminées par un zéro.
            let status =
                unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr()) };
            // Déjà absente : c'est le résultat voulu.
            return if status == ERROR_SUCCESS || status == 2 {
                Ok(())
            } else {
                Err(format!("registre : erreur {status}"))
            };
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let command = wide(&format!("\"{}\" {}", exe.display(), super::HIDDEN_FLAG));
        let bytes = u32::try_from(command.len() * 2).map_err(|e| e.to_string())?;
        // SAFETY : `command` vit jusqu'à la fin de l'appel, `bytes` est sa taille exacte.
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                REG_SZ,
                command.as_ptr().cast(),
                bytes,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("registre : erreur {status}"))
        }
    }
}

#[cfg(not(windows))]
mod login {
    pub fn available() -> bool {
        false
    }
    pub fn enabled() -> bool {
        false
    }
    pub fn set(_on: bool) -> Result<(), String> {
        Err("disponible sous Windows seulement".into())
    }
}
