//! Cas d'usage « recevoir un paquet de l'encodeur ». Chemin chaud : appelé ~60 fois par seconde
//! pour la vidéo et ~50 fois par seconde par piste audio. Aucune I/O ; pendant une partie
//! enregistrée en entier, un envoi sur un canal vers le thread d'écriture.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use kairos_domain::EncodedPacket;

use crate::ports::PacketSink;
use crate::state::{lock, RecordingState};
use crate::usecases::matches::RecordMatches;

#[derive(Debug, Clone)]
pub struct ReplayIngest {
    state: Arc<RecordingState>,
    matches: RecordMatches,
}

impl ReplayIngest {
    #[must_use]
    pub fn new(state: Arc<RecordingState>, matches: RecordMatches) -> Self {
        Self { state, matches }
    }
}

impl PacketSink for ReplayIngest {
    fn on_packet(&self, packet: EncodedPacket) {
        self.state.packets_in.fetch_add(1, Ordering::Relaxed);
        // Partie entière : le paquet part aussi vers son fichier (copie d'un `Arc`, sans I/O ici).
        self.matches.on_packet(&packet);
        if lock(&self.state.buffer).push(packet).is_err() {
            // Paquet hors d'ordre : on l'écarte plutôt que de corrompre le buffer.
            self.state.packets_rejected.fetch_add(1, Ordering::Relaxed);
        }
    }
}
