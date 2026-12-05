//! Réglages modifiables par l'IPC : `kairos.toml` est validé puis réécrit. L'auto-clip, le
//! raccourci et les parties enregistrées en entier s'appliquent tout de suite ; le reste (capture, audio, buffer, dossier) au
//! prochain démarrage du moteur.

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use kairos_application::Kairos;
use kairos_infrastructure::config::AppConfig;
use kairos_ipc::{SettingsDto, SettingsError, SettingsPort};
use serde_json::Value;

use crate::hotkey::HotkeySlot;

pub struct ConfigFile {
    path: PathBuf,
    /// Réglages du fichier au démarrage (sans les options de la ligne de commande).
    started: AppConfig,
    current: Mutex<AppConfig>,
    app: Kairos,
    hotkey: HotkeySlot,
}

impl ConfigFile {
    #[must_use]
    pub fn new(path: PathBuf, started: AppConfig, app: Kairos, hotkey: HotkeySlot) -> Self {
        Self {
            path,
            current: Mutex::new(started.clone()),
            started,
            app,
            hotkey,
        }
    }

    fn dto(&self, config: &AppConfig) -> Result<SettingsDto, SettingsError> {
        Ok(SettingsDto {
            config: serde_json::to_value(config).map_err(|e| SettingsError(e.to_string()))?,
            path: self.path.display().to_string(),
            restart_required: needs_restart(&self.started, config),
        })
    }
}

/// Sections lues seulement au démarrage.
fn needs_restart(started: &AppConfig, now: &AppConfig) -> bool {
    started.buffer != now.buffer
        || started.clips != now.clips
        || started.video != now.video
        || started.audio != now.audio
        || started.ipc != now.ipc
}

impl SettingsPort for ConfigFile {
    fn get(&self) -> Result<SettingsDto, SettingsError> {
        let current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        self.dto(&current)
    }

    fn set(&self, value: Value) -> Result<SettingsDto, SettingsError> {
        let next: AppConfig = serde_json::from_value(value)
            .map_err(|e| SettingsError(format!("réglages illisibles : {e}")))?;
        next.validate().map_err(|e| SettingsError(e.to_string()))?;

        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let hotkey_changed = next.hotkeys != current.hotkeys;
        if hotkey_changed {
            self.hotkey.apply(&next).map_err(SettingsError)?;
        }
        if let Err(e) = next.save(&self.path) {
            if hotkey_changed {
                let _ = self.hotkey.apply(&current);
            }
            return Err(SettingsError(e.to_string()));
        }
        self.app.set_auto_clip_policy(next.auto_clip_policy());
        self.app.set_match_games(next.match_games());
        tracing::info!(path = %self.path.display(), "réglages enregistrés");
        *current = next;
        self.dto(&current)
    }
}

#[cfg(test)]
mod tests {
    use super::needs_restart;
    use kairos_infrastructure::config::AppConfig;

    #[test]
    fn only_startup_sections_need_a_restart() {
        let started = AppConfig::default();
        let mut live = started.clone();
        live.auto_clip.min_streak = 2;
        live.hotkeys.save_clip = "Alt+F9".into();
        assert!(!needs_restart(&started, &live));
        let mut later = started.clone();
        later.video.fps = 30;
        assert!(needs_restart(&started, &later));
    }
}
