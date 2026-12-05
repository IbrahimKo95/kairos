//! Migrations, appliquées dans l'ordre selon `PRAGMA user_version`.

use rusqlite::Connection;

const MIGRATIONS: &[&str] = &[
    // v1
    "CREATE TABLE sessions (
        id                 INTEGER PRIMARY KEY,
        game               TEXT,
        started_at_us      INTEGER NOT NULL,
        started_at_unix_ms INTEGER NOT NULL,
        ended_at_us        INTEGER
    );
    CREATE TABLE clips (
        id                 INTEGER PRIMARY KEY,
        session_id         INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        game               TEXT,
        title              TEXT NOT NULL,
        trigger            TEXT NOT NULL,
        path               TEXT NOT NULL,
        start_us           INTEGER NOT NULL,
        end_us             INTEGER NOT NULL,
        size_bytes         INTEGER NOT NULL,
        created_at_unix_ms INTEGER NOT NULL
    );
    CREATE INDEX clips_by_date ON clips(created_at_unix_ms DESC);
    CREATE INDEX clips_by_game ON clips(game, created_at_unix_ms DESC);
    CREATE TABLE events (
        id         INTEGER PRIMARY KEY,
        session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        at_us      INTEGER NOT NULL,
        kind       TEXT NOT NULL,
        source     TEXT NOT NULL
    );
    CREATE INDEX events_by_time ON events(session_id, at_us);
    CREATE TABLE inputs (
        session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        at_us      INTEGER NOT NULL,
        key        INTEGER NOT NULL,
        down       INTEGER NOT NULL
    );
    CREATE INDEX inputs_by_time ON inputs(session_id, at_us);",
    // v2 : jeux reconnus (nom et icône lus sur le PC).
    "CREATE TABLE games (
        id                TEXT PRIMARY KEY,
        name              TEXT NOT NULL,
        icon_png          BLOB,
        last_seen_unix_ms INTEGER NOT NULL
    );",
];

pub(super) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL;",
    )?;
    let current: usize = conn
        .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?
        .try_into()
        .unwrap_or(0);
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(
            None,
            "user_version",
            i64::try_from(i + 1).unwrap_or(i64::MAX),
        )?;
        tx.commit()?;
    }
    Ok(())
}
