//! Adaptateur `ClipNotifier` : diffuse « clip gardé » à tous les clients connectés.

use kairos_application::ports::ClipNotifier;
use kairos_domain::Clip;
use tokio::sync::broadcast;

use crate::protocol::{ClipDto, Push};

#[derive(Debug, Clone)]
pub struct IpcNotifier {
    tx: broadcast::Sender<Push>,
}

impl IpcNotifier {
    #[must_use]
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(64);
        Self { tx }
    }

    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<Push> {
        self.tx.subscribe()
    }
}

impl Default for IpcNotifier {
    fn default() -> Self {
        Self::new()
    }
}

impl ClipNotifier for IpcNotifier {
    fn clip_saved(&self, clip: &Clip) {
        tracing::info!(title = %clip.title, path = %clip.path.display(), "clip gardé");
        // Aucun client connecté n'est pas une erreur.
        let _ = self.tx.send(Push::ClipSaved(ClipDto::from(clip)));
    }

    fn warn(&self, message: &str) {
        tracing::warn!("{message}");
    }
}
