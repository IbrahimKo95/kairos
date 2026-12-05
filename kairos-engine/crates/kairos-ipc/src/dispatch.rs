//! Traduit une requête du protocole en appel de cas d'usage, et le résultat en DTO.

use std::sync::Arc;

use kairos_application::ports::{ClipQuery, Clock};
use kairos_application::{AppError, Kairos};
use kairos_domain::{AutoClipPolicy, ClipId, ClipTrigger, GameId, SessionId, Span};
use serde::Serialize;
use serde_json::Value;

use crate::protocol::{
    user_event, AutoClipDto, ClipDto, ErrorDto, GameDto, HelloDto, Request, SessionDto, StatusDto,
    TimelineDto, PROTOCOL_VERSION,
};
use crate::settings::SettingsPort;

#[derive(Clone)]
pub(crate) struct Dispatcher {
    pub(crate) app: Kairos,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) settings: Option<Arc<dyn SettingsPort>>,
    /// Arrêt demandé par un client (`engine.shutdown`).
    pub(crate) stop: Arc<tokio::sync::Notify>,
}

fn code_of(e: &AppError) -> &'static str {
    match e {
        AppError::NoActiveSession => "no_active_session",
        AppError::SessionAlreadyActive => "session_already_active",
        AppError::NoMediaLayout => "not_recording",
        AppError::ClipNotFound(_) => "clip_not_found",
        AppError::Domain(kairos_domain::DomainError::EmptyBuffer) => "buffer_empty",
        AppError::Domain(_) => "invalid",
        AppError::Port(_) => "internal",
    }
}

pub(crate) fn error(code: &str, message: impl Into<String>) -> ErrorDto {
    ErrorDto {
        code: code.into(),
        message: message.into(),
    }
}

fn from_app(e: &AppError) -> ErrorDto {
    error(code_of(e), e.to_string())
}

fn json(v: impl Serialize) -> Result<Value, ErrorDto> {
    serde_json::to_value(v).map_err(|e| error("internal", e.to_string()))
}

impl Dispatcher {
    fn settings(&self) -> Result<&dyn SettingsPort, ErrorDto> {
        self.settings.as_deref().ok_or_else(|| {
            error(
                "unsupported",
                "ce moteur ne gère pas les réglages par l'IPC",
            )
        })
    }

    /// Appels bloquants (SQLite, écriture MP4) : à exécuter hors du runtime async.
    pub(crate) fn handle(&self, request: Request) -> Result<Value, ErrorDto> {
        let app = &self.app;
        match request {
            Request::Hello => json(HelloDto {
                protocol: PROTOCOL_VERSION,
                engine: env!("CARGO_PKG_VERSION").into(),
                pid: std::process::id(),
            }),
            // L'arrêt lui-même est déclenché par le serveur, une fois la réponse envoyée.
            Request::Shutdown => Ok(serde_json::json!({ "stopping": true })),
            Request::Status => json(StatusDto::from(&app.status())),
            Request::StartSession { game } => {
                let s = app
                    .start_session(game.as_deref().map(GameId::new))
                    .map_err(|e| from_app(&e))?;
                json(SessionDto::from(&s))
            }
            Request::EndSession => json(SessionDto::from(
                &app.end_session().map_err(|e| from_app(&e))?,
            )),
            Request::RecentSessions { limit } => {
                let list = app
                    .recent_sessions(limit.unwrap_or(20))
                    .map_err(|e| from_app(&e))?;
                json(list.iter().map(SessionDto::from).collect::<Vec<_>>())
            }
            Request::ListGames => {
                let list = app.games().map_err(|e| from_app(&e))?;
                json(list.iter().map(GameDto::from).collect::<Vec<_>>())
            }
            Request::SaveClip { seconds, title } => {
                let clip = app
                    .save_clip(seconds.map(Span::from_secs), ClipTrigger::Remote, title)
                    .map_err(|e| from_app(&e))?;
                json(ClipDto::from(&clip))
            }
            Request::ListClips {
                game,
                session,
                limit,
            } => {
                let q = ClipQuery {
                    session: session.map(SessionId),
                    game: game.as_deref().map(GameId::new),
                    limit: limit.unwrap_or(100),
                };
                json(
                    app.list_clips(&q)
                        .map_err(|e| from_app(&e))?
                        .iter()
                        .map(ClipDto::from)
                        .collect::<Vec<_>>(),
                )
            }
            Request::RenameClip { id, title } => json(ClipDto::from(
                &app.rename_clip(ClipId(id), &title)
                    .map_err(|e| from_app(&e))?,
            )),
            Request::DeleteClip { id } => {
                app.delete_clip(ClipId(id)).map_err(|e| from_app(&e))?;
                Ok(Value::Null)
            }
            Request::ClipTimeline { id } => json(TimelineDto::from(
                &app.clip_timeline(ClipId(id)).map_err(|e| from_app(&e))?,
            )),
            Request::RecordEvents { events } => {
                let now = self.clock.now();
                let batch = events
                    .iter()
                    .map(|e| e.to_kind().map(|k| user_event(now, k)))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|m| error("invalid", m))?;
                let pending = app.record_events(&batch).map_err(|e| from_app(&e))?;
                json(serde_json::json!({ "auto_clip_pending": pending.is_some() }))
            }
            Request::GetConfig => json(self.settings()?.get().map_err(|e| error("internal", e.0))?),
            Request::SetConfig { config } => json(
                self.settings()?
                    .set(config)
                    .map_err(|e| error("invalid", e.0))?,
            ),
            Request::GetAutoClip => json(AutoClipDto::from(&app.auto_clip_policy())),
            Request::SetAutoClip(dto) => {
                app.set_auto_clip_policy(AutoClipPolicy::from(&dto));
                json(AutoClipDto::from(&app.auto_clip_policy()))
            }
        }
    }
}
