//! Protocole v1. Toute évolution incompatible incrémente [`PROTOCOL_VERSION`].

use kairos_application::{ClipTimeline, EngineStatus};
use kairos_domain::{
    AutoClipPolicy, Clip, ClipTrigger, EventSource, Game, GameEvent, GameEventKind, InputAction,
    InputKey, Session, Span,
};
use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;

// ------------------------------------------------------------------ requêtes

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct RequestEnvelope {
    pub id: u64,
    #[serde(flatten)]
    pub request: Request,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "method", content = "params")]
pub enum Request {
    #[serde(rename = "hello")]
    Hello,
    #[serde(rename = "status")]
    Status,
    #[serde(rename = "session.start")]
    StartSession { game: Option<String> },
    #[serde(rename = "session.end")]
    EndSession,
    #[serde(rename = "sessions.recent")]
    RecentSessions { limit: Option<u32> },
    #[serde(rename = "games.list")]
    ListGames,
    #[serde(rename = "clip.save")]
    SaveClip {
        seconds: Option<u64>,
        title: Option<String>,
    },
    #[serde(rename = "clips.list")]
    ListClips {
        game: Option<String>,
        session: Option<i64>,
        limit: Option<u32>,
    },
    #[serde(rename = "clip.rename")]
    RenameClip { id: i64, title: String },
    #[serde(rename = "clip.delete")]
    DeleteClip { id: i64 },
    #[serde(rename = "clip.timeline")]
    ClipTimeline { id: i64 },
    /// Pour les modules de jeu externes (API officielles LoL/CS2) ou les tests.
    #[serde(rename = "events.record")]
    RecordEvents { events: Vec<EventDto> },
    #[serde(rename = "autoclip.get")]
    GetAutoClip,
    #[serde(rename = "autoclip.set")]
    SetAutoClip(AutoClipDto),
    /// Réglages enregistrés dans `kairos.toml`.
    #[serde(rename = "config.get")]
    GetConfig,
    /// Remplace les réglages (toutes les sections, mêmes noms que le fichier).
    #[serde(rename = "config.set")]
    SetConfig { config: serde_json::Value },
    /// Arrêt propre du moteur (session close, capture arrêtée), juste après la réponse.
    #[serde(rename = "engine.shutdown")]
    Shutdown,
}

// ------------------------------------------------------------------ réponses

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ResponseEnvelope {
    Ok { id: u64, ok: serde_json::Value },
    Err { id: Option<u64>, error: ErrorDto },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorDto {
    /// Code stable, exploitable par l'interface (ex. `no_active_session`).
    pub code: String,
    /// Message lisible, en français.
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum Push {
    ClipSaved(ClipDto),
}

// ------------------------------------------------------------------ DTO

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloDto {
    pub protocol: u32,
    pub engine: String,
    /// Processus du moteur : permet d'attendre sa fin avant d'en relancer un.
    pub pid: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionDto {
    pub id: i64,
    pub game: Option<String>,
    pub started_at_unix_ms: i64,
    pub active: bool,
    pub duration_ms: Option<u64>,
}

impl From<&Session> for SessionDto {
    fn from(s: &Session) -> Self {
        Self {
            id: s.id.0,
            game: s.game.as_ref().map(|g| g.as_str().to_string()),
            started_at_unix_ms: s.started_at_unix_ms,
            active: s.is_active(),
            duration_ms: s.ended_at.map(|e| e.since(s.started_at).as_millis()),
        }
    }
}

/// Jeu reconnu sur ce PC. `icon` : image PNG en URL `data:`, directement affichable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameDto {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    pub last_seen_unix_ms: i64,
}

impl From<&Game> for GameDto {
    fn from(g: &Game) -> Self {
        Self {
            id: g.id.as_str().to_owned(),
            name: g.name.clone(),
            icon: g
                .icon_png
                .as_deref()
                .map(|png| format!("data:image/png;base64,{}", base64(png))),
            last_seen_unix_ms: g.last_seen_unix_ms,
        }
    }
}

/// Base64 standard (avec `=`), assez pour quelques icônes.
fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ABC[(n >> (18 - 6 * i)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipDto {
    pub id: i64,
    pub session_id: i64,
    pub game: Option<String>,
    pub title: String,
    pub trigger: String,
    pub path: String,
    pub duration_ms: u64,
    pub size_bytes: u64,
    pub created_at_unix_ms: i64,
}

impl From<&Clip> for ClipDto {
    fn from(c: &Clip) -> Self {
        Self {
            id: c.id.0,
            session_id: c.session.0,
            game: c.game.as_ref().map(|g| g.as_str().to_string()),
            title: c.title.clone(),
            trigger: match &c.trigger {
                ClipTrigger::Hotkey => "hotkey".into(),
                ClipTrigger::Voice => "voice".into(),
                ClipTrigger::Remote => "remote".into(),
                ClipTrigger::Auto(_) => "auto".into(),
                ClipTrigger::Match => "match".into(),
            },
            path: c.path.to_string_lossy().into_owned(),
            duration_ms: c.duration().as_millis(),
            size_bytes: c.size_bytes,
            created_at_unix_ms: c.created_at_unix_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusDto {
    pub session: Option<SessionDto>,
    pub recording: bool,
    pub resolution: Option<String>,
    pub fps: Option<u32>,
    pub audio_tracks: Vec<String>,
    pub buffer_window_ms: u64,
    pub buffer_available_ms: u64,
    pub buffer_bytes: u64,
    pub packets_in: u64,
    pub packets_rejected: u64,
    pub auto_clip_pending: bool,
    /// La partie en cours est enregistrée en entier.
    #[serde(default)]
    pub match_recording: bool,
}

impl From<&EngineStatus> for StatusDto {
    fn from(s: &EngineStatus) -> Self {
        Self {
            session: s.session.as_ref().map(SessionDto::from),
            recording: s.layout.is_some() && s.buffer_available > Span::ZERO,
            resolution: s
                .layout
                .as_ref()
                .map(|l| format!("{}x{}", l.video.width, l.video.height)),
            fps: s.layout.as_ref().map(|l| l.video.fps),
            audio_tracks: s
                .layout
                .as_ref()
                .map(|l| l.audio.iter().map(|t| t.label.clone()).collect())
                .unwrap_or_default(),
            buffer_window_ms: s.buffer_window.as_millis(),
            buffer_available_ms: s.buffer_available.as_millis(),
            buffer_bytes: s.buffer_bytes,
            packets_in: s.packets_in,
            packets_rejected: s.packets_rejected,
            auto_clip_pending: s.auto_clip_pending,
            match_recording: s.match_recording,
        }
    }
}

/// Événement de jeu côté protocole. `kind` : `kill`, `death`, `assist`, `objective`,
/// `round_end`, `match_end`, `bookmark`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventDto {
    pub kind: String,
    /// Position depuis le début du clip (timeline) ; ignoré à l'enregistrement (horodaté à réception).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streak: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub won: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl EventDto {
    #[must_use]
    pub fn from_kind(kind: &GameEventKind, offset: Option<Span>) -> Self {
        let mut dto = Self {
            kind: String::new(),
            offset_ms: offset.map(Span::as_millis),
            streak: None,
            name: None,
            won: None,
            label: Some(kind.label()),
        };
        dto.kind = match kind {
            GameEventKind::Kill { streak } => {
                dto.streak = Some(*streak);
                "kill"
            }
            GameEventKind::Death => "death",
            GameEventKind::Assist => "assist",
            GameEventKind::Objective(n) => {
                dto.name = Some(n.clone());
                "objective"
            }
            GameEventKind::RoundEnd { won } => {
                dto.won = Some(*won);
                "round_end"
            }
            GameEventKind::MatchEnd { won } => {
                dto.won = Some(*won);
                "match_end"
            }
            GameEventKind::Bookmark => "bookmark",
        }
        .to_string();
        dto
    }

    /// # Errors
    /// Type inconnu ou champ obligatoire manquant.
    pub fn to_kind(&self) -> Result<GameEventKind, String> {
        Ok(match self.kind.as_str() {
            "kill" => GameEventKind::Kill {
                streak: self.streak.unwrap_or(1).max(1),
            },
            "death" => GameEventKind::Death,
            "assist" => GameEventKind::Assist,
            "objective" => GameEventKind::Objective(
                self.name
                    .clone()
                    .filter(|n| !n.is_empty())
                    .ok_or("`name` requis pour un objectif")?,
            ),
            "round_end" => GameEventKind::RoundEnd {
                won: self.won.ok_or("`won` requis")?,
            },
            "match_end" => GameEventKind::MatchEnd {
                won: self.won.ok_or("`won` requis")?,
            },
            "bookmark" => GameEventKind::Bookmark,
            other => return Err(format!("type d'événement inconnu : {other}")),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputDto {
    pub offset_ms: u64,
    /// `vk:<code>` pour le clavier, `mouse:left|right|middle|x1|x2` pour la souris.
    pub key: String,
    pub down: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineDto {
    pub clip: ClipDto,
    pub events: Vec<EventDto>,
    pub inputs: Vec<InputDto>,
}

impl From<&ClipTimeline> for TimelineDto {
    fn from(t: &ClipTimeline) -> Self {
        Self {
            clip: ClipDto::from(&t.clip),
            events: t
                .events
                .iter()
                .map(|e| EventDto::from_kind(&e.item.kind, Some(e.offset)))
                .collect(),
            inputs: t
                .inputs
                .iter()
                .map(|i| InputDto {
                    offset_ms: i.offset.as_millis(),
                    key: match i.item.key {
                        InputKey::Keyboard(vk) => format!("vk:{vk}"),
                        InputKey::MouseLeft => "mouse:left".into(),
                        InputKey::MouseRight => "mouse:right".into(),
                        InputKey::MouseMiddle => "mouse:middle".into(),
                        InputKey::MouseX1 => "mouse:x1".into(),
                        InputKey::MouseX2 => "mouse:x2".into(),
                    },
                    down: i.item.action == InputAction::Down,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoClipDto {
    pub enabled: bool,
    pub min_streak: u8,
    pub on_objectives: bool,
    pub pre_roll_seconds: u64,
    pub post_roll_seconds: u64,
    pub max_length_seconds: u64,
}

impl From<&AutoClipPolicy> for AutoClipDto {
    fn from(p: &AutoClipPolicy) -> Self {
        Self {
            enabled: p.enabled,
            min_streak: p.min_streak,
            on_objectives: p.on_objectives,
            pre_roll_seconds: p.pre_roll.as_millis() / 1000,
            post_roll_seconds: p.post_roll.as_millis() / 1000,
            max_length_seconds: p.max_length.as_millis() / 1000,
        }
    }
}

impl From<&AutoClipDto> for AutoClipPolicy {
    fn from(d: &AutoClipDto) -> Self {
        Self {
            enabled: d.enabled,
            min_streak: d.min_streak.max(1),
            on_objectives: d.on_objectives,
            pre_roll: Span::from_secs(d.pre_roll_seconds.min(120)),
            post_roll: Span::from_secs(d.post_roll_seconds.min(30)),
            max_length: Span::from_secs(d.max_length_seconds.clamp(5, 600)),
        }
    }
}

/// Événement reçu par l'IPC, horodaté par le moteur.
#[must_use]
pub fn user_event(at: kairos_domain::Timestamp, kind: GameEventKind) -> GameEvent {
    GameEvent {
        at,
        kind,
        source: EventSource::GameApi,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xff, 0xfe]), "//4=");
    }

    #[test]
    fn requests_parse_from_plain_json() {
        let r: RequestEnvelope = serde_json::from_str(
            r#"{"id":3,"method":"clip.save","params":{"seconds":20,"title":null}}"#,
        )
        .unwrap();
        assert_eq!(
            r.request,
            Request::SaveClip {
                seconds: Some(20),
                title: None
            }
        );
        let r: RequestEnvelope = serde_json::from_str(r#"{"id":4,"method":"status"}"#).unwrap();
        assert_eq!(r.request, Request::Status);
    }

    #[test]
    fn errors_serialize_with_code() {
        let e = ResponseEnvelope::Err {
            id: Some(1),
            error: ErrorDto {
                code: "x".into(),
                message: "y".into(),
            },
        };
        assert_eq!(
            serde_json::to_string(&e).unwrap(),
            r#"{"id":1,"error":{"code":"x","message":"y"}}"#
        );
    }

    #[test]
    fn event_dto_roundtrips() {
        for k in [
            GameEventKind::Kill { streak: 3 },
            GameEventKind::Objective("baron".into()),
            GameEventKind::RoundEnd { won: true },
        ] {
            assert_eq!(EventDto::from_kind(&k, None).to_kind().unwrap(), k);
        }
        let bad = EventDto {
            kind: "objective".into(),
            offset_ms: None,
            streak: None,
            name: None,
            won: None,
            label: None,
        };
        assert!(bad.to_kind().is_err());
    }
}
