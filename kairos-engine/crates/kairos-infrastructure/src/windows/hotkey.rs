//! Raccourci clavier global (`RegisterHotKey`) : marche même quand le jeu a le focus, sans
//! crochet clavier bas niveau (moins suspect pour les anti-triches) et sans coût en dehors
//! de l'appui.
//!
//! Un thread dédié possède la file de messages qui reçoit `WM_HOTKEY`. L'action appelée doit
//! rendre la main vite : sauvegarder un clip se fait ailleurs.

use std::sync::mpsc;
use std::thread::JoinHandle;

use kairos_application::ports::{PortError, PortErrorKind, PortResult};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, MOD_WIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_HOTKEY, WM_QUIT,
};

use crate::hotkey::{Hotkey, Key};

const ID: i32 = 1;

fn virtual_key(key: Key) -> u32 {
    match key {
        Key::F(n) => 0x70 + u32::from(n) - 1, // VK_F1 = 0x70
        Key::Letter(c) => u32::from(c),       // VK_A… = 'A'…
        Key::Digit(d) => 0x30 + u32::from(d), // VK_0… = '0'…
        Key::Insert => 0x2D,
        Key::Delete => 0x2E,
        Key::Home => 0x24,
        Key::End => 0x23,
        Key::PageUp => 0x21,
        Key::PageDown => 0x22,
        Key::Pause => 0x13,
        Key::ScrollLock => 0x91,
    }
}

fn modifiers(hotkey: Hotkey) -> HOT_KEY_MODIFIERS {
    let m = hotkey.modifiers;
    // Une touche maintenue ne déclenche qu'une fois.
    let mut flags = MOD_NOREPEAT;
    for (on, flag) in [
        (m.ctrl, MOD_CONTROL),
        (m.alt, MOD_ALT),
        (m.shift, MOD_SHIFT),
        (m.win, MOD_WIN),
    ] {
        if on {
            flags |= flag;
        }
    }
    flags
}

/// Écoute un raccourci jusqu'à ce qu'il soit libéré (`Drop`).
pub struct HotkeyListener {
    hotkey: Hotkey,
    thread_id: u32,
    worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for HotkeyListener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HotkeyListener")
            .field("hotkey", &self.hotkey.to_string())
            .finish_non_exhaustive()
    }
}

impl HotkeyListener {
    /// Raccourci écouté.
    #[must_use]
    pub fn hotkey(&self) -> Hotkey {
        self.hotkey
    }

    /// Enregistre `hotkey` et appelle `action` à chaque appui.
    ///
    /// # Errors
    /// Raccourci déjà pris par une autre application (logiciel de la carte graphique, Discord…).
    pub fn start(hotkey: Hotkey, action: impl Fn() + Send + 'static) -> PortResult<Self> {
        let (ready_tx, ready_rx) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("kairos-hotkey".into())
            .spawn(move || {
                // SAFETY : appels Win32 sur la file de messages de ce thread ; `msg` vit pendant
                // chaque appel ; le raccourci est libéré par le même thread en sortie.
                unsafe {
                    let mut msg = MSG::default();
                    // Crée la file de messages avant d'annoncer le thread prêt, pour que
                    // `PostThreadMessageW(WM_QUIT)` ne puisse pas se perdre.
                    let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                    let thread_id = GetCurrentThreadId();
                    let registered =
                        RegisterHotKey(None, ID, modifiers(hotkey), virtual_key(hotkey.key));
                    let ok = registered.is_ok();
                    let _ = ready_tx.send(registered.map(|()| thread_id));
                    if !ok {
                        return;
                    }
                    // GetMessageW : 0 sur WM_QUIT, -1 sur erreur.
                    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                        if msg.message == WM_HOTKEY && msg.wParam.0 == ID as usize {
                            action();
                        }
                    }
                    let _ = UnregisterHotKey(None, ID);
                }
            })
            .map_err(|e| {
                PortError::with_source(PortErrorKind::Unavailable, "thread du raccourci", e)
            })?;
        match ready_rx.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                hotkey,
                thread_id,
                worker: Some(worker),
            }),
            Ok(Err(e)) => {
                let _ = worker.join();
                Err(PortError::with_source(
                    PortErrorKind::Unavailable,
                    format!("raccourci {hotkey} déjà utilisé par une autre application"),
                    e,
                ))
            }
            Err(_) => {
                let _ = worker.join();
                Err(PortError::new(
                    PortErrorKind::Unavailable,
                    "le thread du raccourci s'est arrêté",
                ))
            }
        }
    }
}

impl Drop for HotkeyListener {
    fn drop(&mut self) {
        // SAFETY : message posté à un thread dont la file existe (créée avant `start`).
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_keys_to_windows_virtual_keys() {
        assert_eq!(virtual_key(Key::F(1)), 0x70);
        assert_eq!(virtual_key(Key::F(8)), 0x77);
        assert_eq!(virtual_key(Key::Letter('K')), 0x4B);
        assert_eq!(virtual_key(Key::Digit(5)), 0x35);
        let alt_f8: Hotkey = "Alt+F8".parse().unwrap_or_else(|_| unreachable!());
        assert_eq!(modifiers(alt_f8), MOD_ALT | MOD_NOREPEAT);
    }
}
