//! État partagé du moteur pendant l'enregistrement.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, RwLock};

use kairos_domain::{MediaLayout, PendingAutoClip, ReplayBuffer, ReplayLimits, Session, Span};

/// Un verrou empoisonné (panique dans un autre thread) ne doit pas faire tomber l'enregistrement :
/// on récupère la donnée, elle reste cohérente car chaque opération du domaine est atomique.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug)]
pub struct RecordingState {
    pub(crate) buffer: Mutex<ReplayBuffer>,
    pub(crate) layout: RwLock<Option<MediaLayout>>,
    pub(crate) session: Mutex<Option<Session>>,
    pub(crate) pending_auto: Mutex<Option<PendingAutoClip>>,
    pub(crate) packets_in: AtomicU64,
    pub(crate) packets_rejected: AtomicU64,
}

/// Vue d'ensemble pour l'interface et le widget de la barre des tâches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineStatus {
    pub session: Option<Session>,
    pub layout: Option<MediaLayout>,
    pub buffer_window: Span,
    pub buffer_available: Span,
    pub buffer_bytes: u64,
    pub packets_in: u64,
    pub packets_rejected: u64,
    pub auto_clip_pending: bool,
    /// Une partie entière est en cours d'enregistrement.
    pub match_recording: bool,
}

impl RecordingState {
    #[must_use]
    pub fn new(limits: ReplayLimits) -> Self {
        Self {
            buffer: Mutex::new(ReplayBuffer::new(limits)),
            layout: RwLock::new(None),
            session: Mutex::new(None),
            pending_auto: Mutex::new(None),
            packets_in: AtomicU64::new(0),
            packets_rejected: AtomicU64::new(0),
        }
    }

    pub fn set_layout(&self, layout: MediaLayout) {
        *self.layout.write().unwrap_or_else(PoisonError::into_inner) = Some(layout);
    }

    #[must_use]
    pub fn layout(&self) -> Option<MediaLayout> {
        self.layout
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    #[must_use]
    pub fn active_session(&self) -> Option<Session> {
        lock(&self.session).clone()
    }

    #[must_use]
    pub fn status(&self) -> EngineStatus {
        let (window, available, bytes) = {
            let b = lock(&self.buffer);
            (b.limits().window, b.available(), b.bytes() as u64)
        };
        EngineStatus {
            session: self.active_session(),
            layout: self.layout(),
            buffer_window: window,
            buffer_available: available,
            buffer_bytes: bytes,
            packets_in: self.packets_in.load(Ordering::Relaxed),
            packets_rejected: self.packets_rejected.load(Ordering::Relaxed),
            auto_clip_pending: lock(&self.pending_auto).is_some(),
            match_recording: false,
        }
    }
}
