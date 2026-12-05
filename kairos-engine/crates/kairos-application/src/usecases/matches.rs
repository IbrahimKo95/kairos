//! Enregistrer la partie entière, pour les jeux choisis : du lancement du jeu à sa fermeture,
//! en plus de la mémoire tampon. Les paquets sont ceux que l'encodeur produit déjà : aucun
//! travail de plus pour le GPU, seulement de l'écriture sur le disque.
//!
//! Une partie = une session de jeu. Elle commence à la première image clé de la session et
//! devient un clip (déclencheur [`ClipTrigger::Match`]) quand la session se termine.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use kairos_domain::{
    Clip, ClipTrigger, EncodedPacket, GameId, NewClip, Session, SessionId, Span, Timestamp, TrackId,
};

use crate::error::AppError;
use crate::ports::{ClipNotifier, ClipRepository, ClipStorage, Clock, StreamMuxer, StreamWriter};
use crate::state::{lock, RecordingState};

/// Titre des parties enregistrées.
pub const MATCH_TITLE: &str = "Partie complète";

/// En dessous, ce n'était pas une partie (jeu ouvert puis refermé) : rien n'est gardé.
const MIN_LENGTH: Span = Span::from_secs(20);

struct Recording {
    session: SessionId,
    game: GameId,
    path: PathBuf,
    created_at_unix_ms: i64,
    writer: Box<dyn StreamWriter>,
    /// Première image clé : rien n'est écrit avant.
    start: Option<Timestamp>,
    end: Timestamp,
}

struct Inner {
    state: Arc<RecordingState>,
    muxer: Arc<dyn StreamMuxer>,
    storage: Arc<dyn ClipStorage>,
    clips: Arc<dyn ClipRepository>,
    notifier: Arc<dyn ClipNotifier>,
    clock: Arc<dyn Clock>,
    games: RwLock<HashSet<GameId>>,
    /// Lu à chaque paquet sans prendre de verrou quand rien n'est enregistré.
    active: AtomicBool,
    recording: Mutex<Option<Recording>>,
}

#[derive(Clone)]
pub struct RecordMatches {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for RecordMatches {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordMatches")
            .field("active", &self.is_recording())
            .finish_non_exhaustive()
    }
}

impl RecordMatches {
    #[must_use]
    pub fn new(
        state: Arc<RecordingState>,
        muxer: Arc<dyn StreamMuxer>,
        storage: Arc<dyn ClipStorage>,
        clips: Arc<dyn ClipRepository>,
        notifier: Arc<dyn ClipNotifier>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                state,
                muxer,
                storage,
                clips,
                notifier,
                clock,
                games: RwLock::new(HashSet::new()),
                active: AtomicBool::new(false),
                recording: Mutex::new(None),
            }),
        }
    }

    /// Une partie est en cours d'enregistrement.
    #[must_use]
    pub fn is_recording(&self) -> bool {
        self.inner.active.load(Ordering::Relaxed)
    }

    /// Jeux dont chaque partie est enregistrée. S'applique tout de suite à la partie en cours :
    /// elle commence à être enregistrée, ou s'arrête et est gardée.
    pub fn set_games(&self, games: impl IntoIterator<Item = GameId>) {
        *self
            .inner
            .games
            .write()
            .unwrap_or_else(PoisonError::into_inner) = games.into_iter().collect();
        let current = self.inner.state.active_session();
        let recorded_game = lock(&self.inner.recording).as_ref().map(|r| r.game.clone());
        match (current, recorded_game) {
            (Some(session), None) => self.begin(&session),
            (_, Some(game)) if !self.wants(&game) => self.finish(),
            _ => {}
        }
    }

    fn wants(&self, game: &GameId) -> bool {
        self.inner
            .games
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(game)
    }

    /// La session vient de changer : la partie précédente est gardée, la suivante commence si
    /// son jeu est choisi.
    pub fn follow(&self, session: &Session) {
        self.finish();
        self.begin(session);
    }

    fn begin(&self, session: &Session) {
        let Some(game) = session.game.clone().filter(|g| self.wants(g)) else {
            return;
        };
        if let Err(e) = self.open(session.id, game) {
            self.inner
                .notifier
                .warn(&format!("enregistrement de la partie impossible : {e}"));
        }
    }

    fn open(&self, session: SessionId, game: GameId) -> Result<(), AppError> {
        let layout = self.inner.state.layout().ok_or(AppError::NoMediaLayout)?;
        let created_at_unix_ms = self.inner.clock.unix_millis();
        let path = self
            .inner
            .storage
            .path_for(Some(&game), created_at_unix_ms, MATCH_TITLE)?;
        let writer = self.inner.muxer.open(&layout, &path)?;
        let mut slot = lock(&self.inner.recording);
        if let Some(old) = slot.take() {
            old.writer.abort();
        }
        *slot = Some(Recording {
            session,
            game,
            path,
            created_at_unix_ms,
            writer,
            start: None,
            end: Timestamp::default(),
        });
        self.inner.active.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Chemin chaud : appelé pour chaque paquet de l'encodeur.
    pub fn on_packet(&self, packet: &EncodedPacket) {
        if !self.inner.active.load(Ordering::Relaxed) {
            return;
        }
        let mut slot = lock(&self.inner.recording);
        let Some(r) = slot.as_mut() else {
            return;
        };
        match r.start {
            None if packet.track == TrackId::Video && packet.keyframe => {
                r.start = Some(packet.dts);
            }
            // Avant la première image clé, ou en retard sur elle : la vidéo ne pourrait pas
            // les afficher, et les pistes doivent commencer ensemble.
            None => return,
            Some(start) if packet.dts < start => return,
            Some(_) => {}
        }
        r.end = r.end.max(packet.dts + packet.duration);
        r.writer.push(packet.clone());
    }

    /// Termine la partie en cours (fermeture du jeu, arrêt du moteur) et la range parmi les
    /// clips. Ne fait rien si aucune partie n'est enregistrée.
    pub fn finish(&self) {
        // Le verrou est rendu avant d'écrire la fin du fichier : l'encodeur n'attend jamais.
        let Some(r) = lock(&self.inner.recording).take() else {
            return;
        };
        self.inner.active.store(false, Ordering::Relaxed);
        if let Err(e) = self.keep(r) {
            self.inner
                .notifier
                .warn(&format!("partie enregistrée perdue : {e}"));
        }
    }

    fn keep(&self, r: Recording) -> Result<Option<Clip>, AppError> {
        let Some(start) = r.start.filter(|s| r.end.since(*s) >= MIN_LENGTH) else {
            r.writer.abort();
            return Ok(None);
        };
        let size_bytes = match r.writer.finish() {
            Ok(size) => size,
            Err(e) => {
                let _ = self.inner.storage.remove(&r.path);
                return Err(e.into());
            }
        };
        let clip = self.inner.clips.insert(NewClip {
            session: r.session,
            game: Some(r.game),
            title: MATCH_TITLE.to_owned(),
            trigger: ClipTrigger::Match,
            path: r.path,
            start,
            end: r.end,
            size_bytes,
            created_at_unix_ms: r.created_at_unix_ms,
        })?;
        self.inner.notifier.clip_saved(&clip);
        Ok(Some(clip))
    }
}
