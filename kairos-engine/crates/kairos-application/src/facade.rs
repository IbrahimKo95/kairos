//! Point d'entrée unique pour les couches de présentation (IPC, raccourcis, tray).
//! Assemble les cas d'usage à partir des ports fournis par la racine de composition.

use std::sync::{Arc, PoisonError, RwLock};

use kairos_domain::{
    AutoClipPolicy, Clip, ClipId, ClipTrigger, Game, GameEvent, GameId, InputEvent, MediaLayout,
    PendingAutoClip, ReplayLimits, Session, Span,
};

use crate::error::AppError;
use crate::ports::{
    ClipMuxer, ClipNotifier, ClipQuery, ClipRepository, ClipStorage, Clock, EventRepository,
    GameCatalog, InputLog, PacketSink, SessionRepository, StreamMuxer,
};
use crate::state::{EngineStatus, RecordingState};
use crate::usecases::events::{FireDueAutoClip, RecordGameEvents, RecordInputs};
use crate::usecases::game::FollowGame;
use crate::usecases::ingest::ReplayIngest;
use crate::usecases::library::ClipLibrary;
use crate::usecases::matches::RecordMatches;
use crate::usecases::save_clip::{SaveClip, SaveClipRequest};
use crate::usecases::session::{EndSession, StartSession};
use crate::usecases::timeline::{ClipTimeline, GetClipTimeline};

/// Tous les adaptateurs dont l'application a besoin.
#[derive(Clone)]
pub struct KairosDeps {
    pub clock: Arc<dyn Clock>,
    pub sessions: Arc<dyn SessionRepository>,
    pub games: Arc<dyn GameCatalog>,
    pub clips: Arc<dyn ClipRepository>,
    pub events: Arc<dyn EventRepository>,
    pub inputs: Arc<dyn InputLog>,
    pub storage: Arc<dyn ClipStorage>,
    pub muxer: Arc<dyn ClipMuxer>,
    /// Écriture au fil de l'eau des parties entières.
    pub streams: Arc<dyn StreamMuxer>,
    pub notifier: Arc<dyn ClipNotifier>,
}

impl std::fmt::Debug for KairosDeps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KairosDeps")
    }
}

#[derive(Debug, Clone)]
pub struct Kairos {
    state: Arc<RecordingState>,
    policy: Arc<RwLock<AutoClipPolicy>>,
    default_clip_length: Span,
    ingest: ReplayIngest,
    start_session: StartSession,
    end_session: EndSession,
    follow_game: FollowGame,
    save_clip: SaveClip,
    record_events: RecordGameEvents,
    record_inputs: RecordInputs,
    fire_auto: FireDueAutoClip,
    library: ClipLibrary,
    timeline: GetClipTimeline,
    matches: RecordMatches,
}

impl Kairos {
    #[must_use]
    pub fn new(
        deps: KairosDeps,
        limits: ReplayLimits,
        policy: AutoClipPolicy,
        default_clip_length: Span,
    ) -> Self {
        let state = Arc::new(RecordingState::new(limits));
        let policy = Arc::new(RwLock::new(policy));
        let save_clip = SaveClip::new(
            state.clone(),
            deps.events.clone(),
            deps.clips.clone(),
            deps.storage.clone(),
            deps.muxer.clone(),
            deps.notifier.clone(),
            deps.clock.clone(),
        );
        let start_session =
            StartSession::new(state.clone(), deps.sessions.clone(), deps.clock.clone());
        let end_session = EndSession::new(state.clone(), deps.sessions.clone(), deps.clock.clone());
        let matches = RecordMatches::new(
            state.clone(),
            deps.streams.clone(),
            deps.storage.clone(),
            deps.clips.clone(),
            deps.notifier.clone(),
            deps.clock.clone(),
        );
        Self {
            ingest: ReplayIngest::new(state.clone(), matches.clone()),
            matches,
            follow_game: FollowGame::new(
                state.clone(),
                deps.games,
                start_session.clone(),
                end_session.clone(),
            ),
            start_session,
            end_session,
            record_events: RecordGameEvents::new(
                state.clone(),
                deps.events.clone(),
                policy.clone(),
            ),
            record_inputs: RecordInputs::new(state.clone(), deps.inputs.clone()),
            fire_auto: FireDueAutoClip::new(
                state.clone(),
                save_clip.clone(),
                policy.clone(),
                deps.clock.clone(),
            ),
            library: ClipLibrary::new(
                deps.clips.clone(),
                deps.sessions.clone(),
                deps.storage.clone(),
            ),
            timeline: GetClipTimeline::new(deps.clips, deps.events, deps.inputs),
            save_clip,
            state,
            policy,
            default_clip_length,
        }
    }

    // --- Capture -----------------------------------------------------------

    /// À donner au pipeline de capture : c'est par là qu'arrivent les paquets encodés.
    #[must_use]
    pub fn packet_sink(&self) -> Arc<dyn PacketSink> {
        Arc::new(self.ingest.clone())
    }

    pub fn media_ready(&self, layout: MediaLayout) {
        self.state.set_layout(layout);
    }

    #[must_use]
    pub fn status(&self) -> EngineStatus {
        EngineStatus {
            match_recording: self.matches.is_recording(),
            ..self.state.status()
        }
    }

    // --- Sessions ----------------------------------------------------------

    /// # Errors
    /// Voir [`StartSession::execute`].
    pub fn start_session(&self, game: Option<GameId>) -> Result<Session, AppError> {
        let session = self.start_session.execute(game)?;
        self.matches.follow(&session);
        Ok(session)
    }

    /// # Errors
    /// Voir [`EndSession::execute`].
    pub fn end_session(&self) -> Result<Session, AppError> {
        // La partie en cours est gardée avant que sa session se ferme.
        self.matches.finish();
        self.end_session.execute()
    }

    // --- Jeux --------------------------------------------------------------

    /// Un jeu est reconnu : il entre au catalogue et prend une session à lui. `None` s'il
    /// l'avait déjà.
    ///
    /// # Errors
    /// Voir [`FollowGame::started`].
    pub fn game_started(&self, game: &Game) -> Result<Option<Session>, AppError> {
        let session = self.follow_game.started(game)?;
        if let Some(s) = &session {
            self.matches.follow(s);
        }
        Ok(session)
    }

    /// Le jeu s'est fermé : sa session est close, une session hors jeu prend la suite.
    ///
    /// # Errors
    /// Voir [`FollowGame::stopped`].
    pub fn game_stopped(&self, game: &Game) -> Result<Option<Session>, AppError> {
        let session = self.follow_game.stopped(game)?;
        if let Some(s) = &session {
            self.matches.follow(s);
        }
        Ok(session)
    }

    /// Jeux dont chaque partie est enregistrée en entier (s'applique à la partie en cours).
    pub fn set_match_games(&self, games: impl IntoIterator<Item = GameId>) {
        self.matches.set_games(games);
    }

    /// Jeux reconnus sur ce PC, du plus récent au plus ancien.
    ///
    /// # Errors
    /// Erreur de stockage.
    pub fn games(&self) -> Result<Vec<Game>, AppError> {
        self.follow_game.list()
    }

    // --- Clips -------------------------------------------------------------

    /// Garde un clip. `length` vaut la durée par défaut si absent.
    ///
    /// # Errors
    /// Voir [`SaveClip::execute`].
    pub fn save_clip(
        &self,
        length: Option<Span>,
        trigger: ClipTrigger,
        title: Option<String>,
    ) -> Result<Clip, AppError> {
        self.save_clip.execute(SaveClipRequest {
            length: length.unwrap_or(self.default_clip_length),
            trigger,
            title,
        })
    }

    /// # Errors
    /// Erreur de stockage.
    pub fn list_clips(&self, query: &ClipQuery) -> Result<Vec<Clip>, AppError> {
        self.library.list(query)
    }

    /// # Errors
    /// Erreur de stockage.
    pub fn recent_sessions(&self, limit: u32) -> Result<Vec<Session>, AppError> {
        self.library.recent_sessions(limit)
    }

    /// # Errors
    /// `ClipNotFound`, titre vide ou erreur de stockage.
    pub fn rename_clip(&self, id: ClipId, title: &str) -> Result<Clip, AppError> {
        self.library.rename(id, title)
    }

    /// # Errors
    /// `ClipNotFound` ou erreur de stockage.
    pub fn delete_clip(&self, id: ClipId) -> Result<(), AppError> {
        self.library.delete(id)
    }

    /// # Errors
    /// `ClipNotFound` ou erreur de stockage.
    pub fn clip_timeline(&self, id: ClipId) -> Result<ClipTimeline, AppError> {
        self.timeline.execute(id)
    }

    // --- Événements --------------------------------------------------------

    /// # Errors
    /// Voir [`RecordGameEvents::execute`].
    pub fn record_events(&self, batch: &[GameEvent]) -> Result<Option<PendingAutoClip>, AppError> {
        self.record_events.execute(batch)
    }

    /// # Errors
    /// Erreur de stockage.
    pub fn record_inputs(&self, batch: &[InputEvent]) -> Result<(), AppError> {
        self.record_inputs.execute(batch)
    }

    /// À appeler régulièrement (≈ 4 fois par seconde suffit).
    ///
    /// # Errors
    /// Erreur de sauvegarde.
    pub fn tick(&self) -> Result<Option<Clip>, AppError> {
        self.fire_auto.execute()
    }

    #[must_use]
    pub fn auto_clip_policy(&self) -> AutoClipPolicy {
        self.policy
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn set_auto_clip_policy(&self, policy: AutoClipPolicy) {
        *self.policy.write().unwrap_or_else(PoisonError::into_inner) = policy;
    }
}
