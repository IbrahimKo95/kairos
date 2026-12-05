//! Ports : ce dont les cas d'usage ont besoin, décrit en termes métier.
//! Les implémentations (SQLite, MP4, Windows…) sont dans `kairos-infrastructure`.

use std::error::Error as StdError;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kairos_domain::{
    Clip, ClipId, EncodedPacket, Game, GameEvent, GameEventKind, GameId, InputEvent, MediaLayout,
    NewClip, NewSession, Session, SessionId, Snapshot, Timestamp,
};

// ---------------------------------------------------------------------------
// Erreur commune à tous les ports
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortErrorKind {
    /// Base de données, fichiers.
    Storage,
    /// Format ou fonctionnalité non pris en charge (ex. HEVC pas encore muxé).
    Unsupported,
    /// Ressource système indisponible (encodeur, périphérique audio…).
    Unavailable,
    /// Données reçues invalides.
    InvalidData,
}

/// Erreur renvoyée par un adaptateur. Garde la cause d'origine sans la faire fuiter dans les types.
#[derive(Debug)]
pub struct PortError {
    pub kind: PortErrorKind,
    pub message: String,
    source: Option<Box<dyn StdError + Send + Sync>>,
}

impl PortError {
    #[must_use]
    pub fn new(kind: PortErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            source: None,
        }
    }

    #[must_use]
    pub fn with_source(
        kind: PortErrorKind,
        message: impl Into<String>,
        source: impl StdError + Send + Sync + 'static,
    ) -> Self {
        Self {
            kind,
            message: message.into(),
            source: Some(Box::new(source)),
        }
    }
}

impl fmt::Display for PortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} : {}", self.kind, self.message)
    }
}

impl StdError for PortError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.source
            .as_deref()
            .map(|e| e as &(dyn StdError + 'static))
    }
}

pub type PortResult<T> = Result<T, PortError>;

// ---------------------------------------------------------------------------
// Temps
// ---------------------------------------------------------------------------

/// Horloge monotone commune à toutes les sources (vidéo, audio, événements, touches).
pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
    /// Heure murale Unix en millisecondes, pour l'affichage uniquement.
    fn unix_millis(&self) -> i64;
}

// ---------------------------------------------------------------------------
// Persistance
// ---------------------------------------------------------------------------

pub trait SessionRepository: Send + Sync {
    fn create(&self, session: NewSession) -> PortResult<Session>;
    fn end(&self, id: SessionId, at: Timestamp) -> PortResult<()>;
    /// Clôt les sessions restées ouvertes par un moteur arrêté sans les finir (plantage,
    /// coupure de courant), à leur dernier instant connu. Renvoie leur nombre.
    fn close_unfinished(&self) -> PortResult<u64>;
    fn get(&self, id: SessionId) -> PortResult<Option<Session>>;
    fn recent(&self, limit: u32) -> PortResult<Vec<Session>>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClipQuery {
    pub session: Option<SessionId>,
    pub game: Option<GameId>,
    pub limit: u32,
}

/// Jeux reconnus sur ce PC (nom, icône), pour les afficher sans liste écrite à la main.
pub trait GameCatalog: Send + Sync {
    /// Ajoute ou met à jour un jeu. Une icône absente ne remplace pas celle déjà connue.
    fn upsert(&self, game: &Game) -> PortResult<()>;
    /// Du plus récemment vu au plus ancien.
    fn list(&self) -> PortResult<Vec<Game>>;
}

pub trait ClipRepository: Send + Sync {
    fn insert(&self, clip: NewClip) -> PortResult<Clip>;
    fn get(&self, id: ClipId) -> PortResult<Option<Clip>>;
    fn list(&self, query: &ClipQuery) -> PortResult<Vec<Clip>>;
    fn rename(&self, id: ClipId, title: &str) -> PortResult<bool>;
    fn delete(&self, id: ClipId) -> PortResult<bool>;
}

pub trait EventRepository: Send + Sync {
    fn append(&self, session: SessionId, events: &[GameEvent]) -> PortResult<()>;
    fn between(
        &self,
        session: SessionId,
        from: Timestamp,
        to: Timestamp,
    ) -> PortResult<Vec<GameEvent>>;
}

pub trait InputLog: Send + Sync {
    fn append(&self, session: SessionId, events: &[InputEvent]) -> PortResult<()>;
    fn between(
        &self,
        session: SessionId,
        from: Timestamp,
        to: Timestamp,
    ) -> PortResult<Vec<InputEvent>>;
}

// ---------------------------------------------------------------------------
// Fichiers de clips
// ---------------------------------------------------------------------------

/// Écrit un snapshot dans un conteneur (MP4) **sans réencoder**.
pub trait ClipMuxer: Send + Sync {
    /// Renvoie la taille du fichier écrit, en octets.
    fn write(&self, layout: &MediaLayout, snapshot: &Snapshot, dest: &Path) -> PortResult<u64>;
}

/// Écrit un enregistrement au fil de l'eau (une partie entière), **sans réencoder**.
pub trait StreamMuxer: Send + Sync {
    /// Prépare `dest` (écrit d'abord à côté, en `.part`). Le premier paquet reçu doit être une
    /// image clé vidéo ; les pistes audio commencent au même instant.
    fn open(&self, layout: &MediaLayout, dest: &Path) -> PortResult<Box<dyn StreamWriter>>;
}

/// Un enregistrement en cours.
pub trait StreamWriter: Send {
    /// Appelé depuis le chemin chaud de l'encodeur : ne bloque pas (l'écriture se fait ailleurs).
    fn push(&mut self, packet: EncodedPacket);
    /// Termine le fichier et le met à sa place. Renvoie sa taille, en octets.
    fn finish(self: Box<Self>) -> PortResult<u64>;
    /// Abandonne l'enregistrement et efface ce qui a été écrit.
    fn abort(self: Box<Self>);
}

/// Où ranger les fichiers.
pub trait ClipStorage: Send + Sync {
    fn path_for(
        &self,
        game: Option<&GameId>,
        created_at_unix_ms: i64,
        title: &str,
    ) -> PortResult<PathBuf>;
    fn remove(&self, path: &Path) -> PortResult<()>;
}

/// Prévient l'utilisateur ou l'interface (notification en jeu, message IPC…).
pub trait ClipNotifier: Send + Sync {
    fn clip_saved(&self, clip: &Clip);
    /// Un souci qui ne doit pas arrêter le moteur (enregistrement de partie impossible…).
    fn warn(&self, _message: &str) {}
}

// ---------------------------------------------------------------------------
// Capture
// ---------------------------------------------------------------------------

/// Reçoit les paquets encodés. Appelé depuis le thread de l'encodeur : doit être très rapide.
pub trait PacketSink: Send + Sync {
    fn on_packet(&self, packet: EncodedPacket);
}

/// Pipeline capture + encodage (Windows Graphics Capture + AMF en prod, flux synthétique en dev).
pub trait MediaSource: Send {
    fn layout(&self) -> MediaLayout;
    /// Démarre la production de paquets vers `sink`. Ne bloque pas.
    fn start(&mut self, sink: Arc<dyn PacketSink>) -> PortResult<()>;
    fn stop(&mut self);
}

/// Petite zone de l'écran en niveaux de gris, réduite sur le GPU avant d'arriver ici.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionFrame {
    /// Nom de la zone, défini par le module de jeu (ex. `"killfeed"`, `"kill_banner"`).
    pub region: String,
    pub at: Timestamp,
    pub width: u32,
    pub height: u32,
    /// Luminance, une valeur par pixel, ligne par ligne.
    pub luma: Vec<u8>,
}

/// Détection d'événements à l'image, propre à un jeu.
pub trait FrameAnalyzer: Send {
    fn game(&self) -> GameId;
    /// Zones dont le module a besoin, en coordonnées relatives (x, y, largeur, hauteur ∈ [0, 1]).
    fn regions(&self) -> Vec<(String, [f32; 4])>;
    fn analyze(&mut self, frame: &RegionFrame) -> Vec<GameEventKind>;
}
