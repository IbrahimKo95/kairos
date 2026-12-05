//! Adaptateur SQLite pour les sessions, clips, événements, touches et jeux.
//! Une seule base locale (`kairos.db`), en mode WAL, versionnée par `PRAGMA user_version`.

mod codec;
mod schema;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use kairos_application::ports::{
    ClipQuery, ClipRepository, EventRepository, GameCatalog, InputLog, PortError, PortErrorKind,
    PortResult, SessionRepository,
};
use kairos_domain::{
    Clip, ClipId, Game, GameEvent, GameId, InputEvent, NewClip, NewSession, Session, SessionId,
    Timestamp,
};
use rusqlite::{params, Connection, OptionalExtension, Row};

#[derive(Debug)]
pub struct SqliteStore {
    conn: Mutex<Connection>,
}

fn db_err(e: rusqlite::Error) -> PortError {
    PortError::with_source(PortErrorKind::Storage, "base de données", e)
}

impl SqliteStore {
    /// Ouvre (ou crée) la base et applique les migrations.
    ///
    /// # Errors
    /// Fichier inaccessible ou migration impossible.
    pub fn open(path: &Path) -> PortResult<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| {
                PortError::with_source(PortErrorKind::Storage, "dossier de la base", e)
            })?;
        }
        Self::init(Connection::open(path).map_err(db_err)?)
    }

    /// Base en mémoire, pour les tests.
    ///
    /// # Errors
    /// Migration impossible.
    pub fn in_memory() -> PortResult<Self> {
        Self::init(Connection::open_in_memory().map_err(db_err)?)
    }

    fn init(conn: Connection) -> PortResult<Self> {
        schema::migrate(&conn).map_err(db_err)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn session_from_row(r: &Row<'_>) -> rusqlite::Result<Session> {
    Ok(Session {
        id: SessionId(r.get(0)?),
        game: r.get::<_, Option<String>>(1)?.map(|g| GameId::new(&g)),
        started_at: Timestamp::from_micros(r.get(2)?),
        started_at_unix_ms: r.get(3)?,
        ended_at: r.get::<_, Option<i64>>(4)?.map(Timestamp::from_micros),
    })
}

const SESSION_COLS: &str = "id, game, started_at_us, started_at_unix_ms, ended_at_us";

impl GameCatalog for SqliteStore {
    fn upsert(&self, game: &Game) -> PortResult<()> {
        self.conn()
            .execute(
                "INSERT INTO games (id, name, icon_png, last_seen_unix_ms) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    icon_png = COALESCE(excluded.icon_png, games.icon_png),
                    last_seen_unix_ms = MAX(excluded.last_seen_unix_ms, games.last_seen_unix_ms)",
                params![
                    game.id.as_str(),
                    game.name,
                    game.icon_png,
                    game.last_seen_unix_ms
                ],
            )
            .map_err(db_err)?;
        Ok(())
    }

    fn list(&self) -> PortResult<Vec<Game>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(
                "SELECT id, name, icon_png, last_seen_unix_ms FROM games
                 ORDER BY last_seen_unix_ms DESC",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Game {
                    id: GameId::new(&r.get::<_, String>(0)?),
                    name: r.get(1)?,
                    icon_png: r.get(2)?,
                    last_seen_unix_ms: r.get(3)?,
                })
            })
            .map_err(db_err)?;
        rows.collect::<Result<_, _>>().map_err(db_err)
    }
}

impl SessionRepository for SqliteStore {
    fn create(&self, s: NewSession) -> PortResult<Session> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO sessions (game, started_at_us, started_at_unix_ms) VALUES (?1, ?2, ?3)",
            params![
                s.game.as_ref().map(GameId::as_str),
                s.started_at.as_micros(),
                s.started_at_unix_ms
            ],
        )
        .map_err(db_err)?;
        Ok(Session {
            id: SessionId(conn.last_insert_rowid()),
            game: s.game,
            started_at: s.started_at,
            started_at_unix_ms: s.started_at_unix_ms,
            ended_at: None,
        })
    }

    fn end(&self, id: SessionId, at: Timestamp) -> PortResult<()> {
        self.conn()
            .execute(
                "UPDATE sessions SET ended_at_us = ?2 WHERE id = ?1",
                params![id.0, at.as_micros()],
            )
            .map_err(db_err)?;
        Ok(())
    }

    fn close_unfinished(&self) -> PortResult<u64> {
        // Dernier instant connu : clip, événement ou touche, sinon le début. Tous datés par
        // l'horloge du moteur qui a ouvert la session : on reste dans la même échelle.
        let n = self
            .conn()
            .execute(
                "UPDATE sessions SET ended_at_us = MAX(started_at_us,
                    COALESCE((SELECT MAX(end_us) FROM clips WHERE session_id = sessions.id), 0),
                    COALESCE((SELECT MAX(at_us) FROM events WHERE session_id = sessions.id), 0),
                    COALESCE((SELECT MAX(at_us) FROM inputs WHERE session_id = sessions.id), 0))
                 WHERE ended_at_us IS NULL",
                [],
            )
            .map_err(db_err)?;
        Ok(n as u64)
    }

    fn get(&self, id: SessionId) -> PortResult<Option<Session>> {
        self.conn()
            .query_row(
                &format!("SELECT {SESSION_COLS} FROM sessions WHERE id = ?1"),
                [id.0],
                session_from_row,
            )
            .optional()
            .map_err(db_err)
    }

    fn recent(&self, limit: u32) -> PortResult<Vec<Session>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {SESSION_COLS} FROM sessions ORDER BY id DESC LIMIT ?1"
            ))
            .map_err(db_err)?;
        let rows = stmt.query_map([limit], session_from_row).map_err(db_err)?;
        rows.collect::<Result<_, _>>().map_err(db_err)
    }
}

const CLIP_COLS: &str =
    "id, session_id, game, title, trigger, path, start_us, end_us, size_bytes, created_at_unix_ms";

fn clip_from_row(r: &Row<'_>) -> rusqlite::Result<Clip> {
    let trigger_tag: String = r.get(4)?;
    Ok(Clip {
        id: ClipId(r.get(0)?),
        session: SessionId(r.get(1)?),
        game: r.get::<_, Option<String>>(2)?.map(|g| GameId::new(&g)),
        title: r.get(3)?,
        trigger: codec::decode_trigger(&trigger_tag).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, e.into())
        })?,
        path: PathBuf::from(r.get::<_, String>(5)?),
        start: Timestamp::from_micros(r.get(6)?),
        end: Timestamp::from_micros(r.get(7)?),
        size_bytes: u64::try_from(r.get::<_, i64>(8)?).unwrap_or(0),
        created_at_unix_ms: r.get(9)?,
    })
}

impl ClipRepository for SqliteStore {
    fn insert(&self, c: NewClip) -> PortResult<Clip> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO clips (session_id, game, title, trigger, path, start_us, end_us, size_bytes, created_at_unix_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                c.session.0,
                c.game.as_ref().map(GameId::as_str),
                c.title,
                codec::encode_trigger(&c.trigger),
                c.path.to_string_lossy(),
                c.start.as_micros(),
                c.end.as_micros(),
                i64::try_from(c.size_bytes).unwrap_or(i64::MAX),
                c.created_at_unix_ms,
            ],
        )
        .map_err(db_err)?;
        Ok(Clip::from_new(ClipId(conn.last_insert_rowid()), c))
    }

    fn get(&self, id: ClipId) -> PortResult<Option<Clip>> {
        self.conn()
            .query_row(
                &format!("SELECT {CLIP_COLS} FROM clips WHERE id = ?1"),
                [id.0],
                clip_from_row,
            )
            .optional()
            .map_err(db_err)
    }

    fn list(&self, q: &ClipQuery) -> PortResult<Vec<Clip>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {CLIP_COLS} FROM clips
                 WHERE (?1 IS NULL OR session_id = ?1) AND (?2 IS NULL OR game = ?2)
                 ORDER BY created_at_unix_ms DESC, id DESC LIMIT ?3"
            ))
            .map_err(db_err)?;
        let rows = stmt
            .query_map(
                params![
                    q.session.map(|s| s.0),
                    q.game.as_ref().map(GameId::as_str),
                    q.limit
                ],
                clip_from_row,
            )
            .map_err(db_err)?;
        rows.collect::<Result<_, _>>().map_err(db_err)
    }

    fn rename(&self, id: ClipId, title: &str) -> PortResult<bool> {
        let n = self
            .conn()
            .execute(
                "UPDATE clips SET title = ?2 WHERE id = ?1",
                params![id.0, title],
            )
            .map_err(db_err)?;
        Ok(n > 0)
    }

    fn delete(&self, id: ClipId) -> PortResult<bool> {
        let n = self
            .conn()
            .execute("DELETE FROM clips WHERE id = ?1", [id.0])
            .map_err(db_err)?;
        Ok(n > 0)
    }
}

impl EventRepository for SqliteStore {
    fn append(&self, session: SessionId, events: &[GameEvent]) -> PortResult<()> {
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(db_err)?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO events (session_id, at_us, kind, source) VALUES (?1, ?2, ?3, ?4)",
                )
                .map_err(db_err)?;
            for e in events {
                stmt.execute(params![
                    session.0,
                    e.at.as_micros(),
                    codec::encode_kind(&e.kind),
                    codec::encode_source(e.source)
                ])
                .map_err(db_err)?;
            }
        }
        tx.commit().map_err(db_err)
    }

    fn between(
        &self,
        session: SessionId,
        from: Timestamp,
        to: Timestamp,
    ) -> PortResult<Vec<GameEvent>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare_cached(
                "SELECT at_us, kind, source FROM events
                 WHERE session_id = ?1 AND at_us BETWEEN ?2 AND ?3 ORDER BY at_us, id",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![session.0, from.as_micros(), to.as_micros()], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            let (at, kind, source) = row.map_err(db_err)?;
            let bad =
                |e: codec::CodecError| PortError::new(PortErrorKind::InvalidData, e.to_string());
            out.push(GameEvent {
                at: Timestamp::from_micros(at),
                kind: codec::decode_kind(&kind).map_err(bad)?,
                source: codec::decode_source(&source).map_err(bad)?,
            });
        }
        Ok(out)
    }
}

impl InputLog for SqliteStore {
    fn append(&self, session: SessionId, events: &[InputEvent]) -> PortResult<()> {
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(db_err)?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO inputs (session_id, at_us, key, down) VALUES (?1, ?2, ?3, ?4)",
                )
                .map_err(db_err)?;
            for e in events {
                stmt.execute(params![
                    session.0,
                    e.at.as_micros(),
                    codec::encode_key(e.key),
                    matches!(e.action, kairos_domain::InputAction::Down)
                ])
                .map_err(db_err)?;
            }
        }
        tx.commit().map_err(db_err)
    }

    fn between(
        &self,
        session: SessionId,
        from: Timestamp,
        to: Timestamp,
    ) -> PortResult<Vec<InputEvent>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare_cached(
                "SELECT at_us, key, down FROM inputs
                 WHERE session_id = ?1 AND at_us BETWEEN ?2 AND ?3 ORDER BY at_us, rowid",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![session.0, from.as_micros(), to.as_micros()], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, bool>(2)?,
                ))
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            let (at, key, down) = row.map_err(db_err)?;
            let key = codec::decode_key(key)
                .map_err(|e| PortError::new(PortErrorKind::InvalidData, e.to_string()))?;
            out.push(InputEvent {
                at: Timestamp::from_micros(at),
                key,
                action: if down {
                    kairos_domain::InputAction::Down
                } else {
                    kairos_domain::InputAction::Up
                },
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use kairos_domain::{ClipTrigger, EventSource, GameEventKind, InputAction, InputKey};

    fn store_with_session() -> (SqliteStore, Session) {
        let store = SqliteStore::in_memory().unwrap();
        let s = store
            .create(NewSession {
                game: Some(GameId::new("valorant")),
                started_at: Timestamp::ZERO,
                started_at_unix_ms: 1,
            })
            .unwrap();
        (store, s)
    }

    #[test]
    fn sessions_roundtrip() {
        let (store, s) = store_with_session();
        store.end(s.id, Timestamp::from_millis(5)).unwrap();
        let got = SessionRepository::get(&store, s.id).unwrap().unwrap();
        assert_eq!(got.ended_at, Some(Timestamp::from_millis(5)));
        assert_eq!(store.recent(10).unwrap().len(), 1);
    }

    #[test]
    fn clips_roundtrip_with_auto_trigger() {
        let (store, s) = store_with_session();
        let clip = store
            .insert(NewClip {
                session: s.id,
                game: s.game.clone(),
                title: "Quadra kill".into(),
                trigger: ClipTrigger::Auto(GameEventKind::Kill { streak: 4 }),
                path: PathBuf::from("/tmp/a.mp4"),
                start: Timestamp::from_millis(1_000),
                end: Timestamp::from_millis(31_000),
                size_bytes: 42,
                created_at_unix_ms: 7,
            })
            .unwrap();
        assert_eq!(ClipRepository::get(&store, clip.id).unwrap().unwrap(), clip);
        let q = ClipQuery {
            game: Some(GameId::new("valorant")),
            limit: 10,
            ..ClipQuery::default()
        };
        assert_eq!(ClipRepository::list(&store, &q).unwrap().len(), 1);
        assert!(store.rename(clip.id, "Ace").unwrap());
        assert!(store.delete(clip.id).unwrap());
        assert!(ClipRepository::get(&store, clip.id).unwrap().is_none());
    }

    #[test]
    fn games_keep_their_icon_and_latest_sighting() {
        let store = SqliteStore::in_memory().unwrap();
        let game = |name: &str, icon: Option<Vec<u8>>, seen| Game {
            id: GameId::new(name),
            name: name.into(),
            icon_png: icon,
            last_seen_unix_ms: seen,
        };
        store.upsert(&game("Elden Ring", Some(vec![7]), 5)).unwrap();
        store.upsert(&game("Hades", None, 9)).unwrap();
        store.upsert(&game("Elden Ring", None, 3)).unwrap();
        let list = GameCatalog::list(&store).unwrap();
        assert_eq!(list[0].name, "Hades");
        assert_eq!(list[1].icon_png, Some(vec![7]));
        assert_eq!(list[1].last_seen_unix_ms, 5);
    }

    #[test]
    fn unfinished_sessions_end_at_their_last_clip() {
        let (store, s) = store_with_session();
        store
            .insert(NewClip {
                session: s.id,
                game: None,
                title: "Ace".into(),
                trigger: ClipTrigger::Hotkey,
                path: PathBuf::from("/tmp/b.mp4"),
                start: Timestamp::from_millis(1_000),
                end: Timestamp::from_millis(9_000),
                size_bytes: 1,
                created_at_unix_ms: 2,
            })
            .unwrap();
        assert_eq!(store.close_unfinished().unwrap(), 1);
        let got = SessionRepository::get(&store, s.id).unwrap().unwrap();
        assert_eq!(got.ended_at, Some(Timestamp::from_millis(9_000)));
        // Déjà close : rien à refaire.
        assert_eq!(store.close_unfinished().unwrap(), 0);
    }

    #[test]
    fn events_and_inputs_are_filtered_by_time() {
        let (store, s) = store_with_session();
        let ev = |ms, kind| GameEvent {
            at: Timestamp::from_millis(ms),
            kind,
            source: EventSource::Vision,
        };
        EventRepository::append(
            &store,
            s.id,
            &[
                ev(1_000, GameEventKind::Kill { streak: 1 }),
                ev(5_000, GameEventKind::Objective("spike".into())),
                ev(9_000, GameEventKind::Death),
            ],
        )
        .unwrap();
        let got = EventRepository::between(
            &store,
            s.id,
            Timestamp::from_millis(2_000),
            Timestamp::from_millis(9_000),
        )
        .unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].kind, GameEventKind::Objective("spike".into()));

        InputLog::append(
            &store,
            s.id,
            &[InputEvent {
                at: Timestamp::from_millis(3_000),
                key: InputKey::MouseLeft,
                action: InputAction::Down,
            }],
        )
        .unwrap();
        let inputs =
            InputLog::between(&store, s.id, Timestamp::ZERO, Timestamp::from_millis(4_000))
                .unwrap();
        assert_eq!(inputs[0].key, InputKey::MouseLeft);
    }

    #[test]
    fn database_file_survives_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kairos.db");
        {
            let store = SqliteStore::open(&path).unwrap();
            store
                .create(NewSession {
                    game: None,
                    started_at: Timestamp::ZERO,
                    started_at_unix_ms: 0,
                })
                .unwrap();
        }
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.recent(5).unwrap().len(), 1);
    }
}
