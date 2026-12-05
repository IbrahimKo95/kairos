//! Raccourci de sauvegarde, remplaçable à chaud quand les réglages changent.

use anyhow::Result;
use kairos_application::Kairos;
use kairos_infrastructure::config::AppConfig;

/// Raccourci actuellement écouté (aucun si désactivé ou pris par une autre application).
pub struct HotkeySlot {
    #[cfg(windows)]
    app: Kairos,
    #[cfg(windows)]
    runtime: tokio::runtime::Handle,
    #[cfg(windows)]
    listener: std::sync::Mutex<Option<kairos_infrastructure::windows::HotkeyListener>>,
}

impl HotkeySlot {
    /// À créer dans le runtime tokio : les clips sont écrits sur ses threads bloquants.
    #[must_use]
    pub fn new(app: &Kairos) -> Self {
        #[cfg(not(windows))]
        let _ = app;
        Self {
            #[cfg(windows)]
            app: app.clone(),
            #[cfg(windows)]
            runtime: tokio::runtime::Handle::current(),
            #[cfg(windows)]
            listener: std::sync::Mutex::new(None),
        }
    }

    /// Au démarrage : un raccourci déjà pris par une autre application n'empêche pas
    /// d'enregistrer, on le signale et on continue.
    ///
    /// # Errors
    /// Raccourci mal écrit dans la configuration.
    pub fn start(&self, config: &AppConfig) -> Result<()> {
        config.save_clip_hotkey()?;
        match self.apply(config) {
            Ok(Some(hotkey)) => tracing::info!(raccourci = %hotkey, "raccourci de sauvegarde prêt"),
            Ok(None) => tracing::info!("raccourci de sauvegarde désactivé"),
            Err(e) => {
                tracing::warn!(error = %e, "raccourci indisponible : change-le dans les réglages")
            }
        }
        Ok(())
    }

    /// Écoute le raccourci de `config` à la place de l'actuel. Renvoie le raccourci écouté.
    ///
    /// # Errors
    /// Raccourci mal écrit, ou déjà pris par une autre application : l'ancien est alors remis.
    #[cfg(windows)]
    pub fn apply(&self, config: &AppConfig) -> Result<Option<String>, String> {
        let wanted = config.save_clip_hotkey().map_err(|e| e.to_string())?;
        let mut slot = self
            .listener
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Libère l'ancien d'abord : le même raccourci peut être réenregistré.
        let previous = slot.take().map(|l| l.hotkey());
        let Some(hotkey) = wanted else {
            return Ok(None);
        };
        match self.listen(hotkey) {
            Ok(listener) => {
                *slot = Some(listener);
                Ok(Some(hotkey.to_string()))
            }
            Err(_) => {
                if let Some(old) = previous {
                    *slot = self.listen(old).ok();
                }
                Err(format!(
                    "le raccourci {hotkey} est déjà utilisé par une autre application"
                ))
            }
        }
    }

    #[cfg(not(windows))]
    #[allow(clippy::unused_self)]
    pub fn apply(&self, config: &AppConfig) -> Result<Option<String>, String> {
        config
            .save_clip_hotkey()
            .map(|h| h.map(|h| h.to_string()))
            .map_err(|e| e.to_string())
    }

    #[cfg(windows)]
    fn listen(
        &self,
        hotkey: kairos_infrastructure::hotkey::Hotkey,
    ) -> kairos_application::ports::PortResult<kairos_infrastructure::windows::HotkeyListener> {
        use kairos_domain::ClipTrigger;
        let app = self.app.clone();
        let runtime = self.runtime.clone();
        kairos_infrastructure::windows::HotkeyListener::start(hotkey, move || {
            let app = app.clone();
            // Écrire le MP4 prend du temps : hors du thread qui écoute le clavier.
            runtime.spawn_blocking(move || match app.save_clip(None, ClipTrigger::Hotkey, None) {
                Ok(clip) => {
                    tracing::info!(id = clip.id.0, titre = %clip.title, "clip gardé (raccourci)");
                }
                Err(e) => tracing::warn!(error = %e, "raccourci : clip non sauvegardé"),
            });
        })
    }
}
