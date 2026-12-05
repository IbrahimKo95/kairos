// « Sessions » : chaque partie jouée, avec ses clips placés sur sa durée.
import { useMemo, useState } from "react";
import { ClipMedia, GameArt } from "../components/ClipMedia";
import { OfflineBanner } from "../components/Chrome";
import { IconSessions } from "../components/Icons";
import type { Clip, Session } from "../lib/engine";
import { clock, day, hour, plural, rise, span } from "../lib/format";
import { game } from "../lib/games";
import { useStore } from "../lib/store";

const WEEK = 7 * 86_400_000;

export function SessionsScreen({ onOpen }: { onOpen: (clip: Clip) => void }) {
  const { sessions, clips, status } = useStore();
  const [filter, setFilter] = useState("all");
  const now = Date.now();

  const byId = useMemo(() => {
    const m = new Map<number, Clip[]>();
    for (const c of clips) m.set(c.session_id, [...(m.get(c.session_id) ?? []), c]);
    for (const list of m.values()) list.sort((a, b) => a.created_at_unix_ms - b.created_at_unix_ms);
    return m;
  }, [clips]);

  const length = (s: Session) => s.duration_ms ?? (s.active ? now - s.started_at_unix_ms : 0);
  // Les moments hors jeu sans clip (entre deux parties) ne sont pas des sessions à revoir.
  const games_played = sessions.filter((s) => s.game || byId.has(s.id));
  const games = [...new Set(games_played.map((s) => s.game ?? ""))].map((id) => game(id || null));
  const shown = games_played.filter((s) => filter === "all" || (s.game ?? "") === filter);
  const week = games_played.filter((s) => now - s.started_at_unix_ms < WEEK);
  const played = week.reduce((t, s) => t + length(s), 0);

  let lastDay = "";

  return (
    <main className="main screen-enter">
      <div className="head">
        <h1>Sessions</h1>
        <span className="sub n">
          Cette semaine · {plural(week.length, "session")}
          {played > 60000 ? ` · ${span(played)} de jeu` : ""}
        </span>
        {games.length > 1 && (
          <div role="group" aria-label="Filtrer par jeu" className="seg glass end">
            <button type="button" aria-pressed={filter === "all"} onClick={() => setFilter("all")}>
              Tous
            </button>
            {games.map((g) => (
              <button key={g.id} type="button" aria-pressed={filter === g.id} onClick={() => setFilter(g.id)}>
                {g.name}
              </button>
            ))}
          </div>
        )}
      </div>

      <OfflineBanner />

      <div className="scroll">
        {shown.length === 0 ? (
          <div className="empty glass">
            <span className="empty-icon">
              <IconSessions size={28} />
            </span>
            <h2>Pas encore de session</h2>
            <p>Une session commence quand le moteur démarre l’enregistrement. Tes parties et leurs clips apparaîtront ici, jour par jour.</p>
          </div>
        ) : (
          <div className="sessions">
            {shown.map((s, i) => {
              const d = day(s.started_at_unix_ms, now);
              const head = d !== lastDay;
              lastDay = d;
              const list = byId.get(s.id) ?? [];
              const g = game(s.game);
              const len = Math.max(1, length(s));
              const live = s.active && status?.session?.id === s.id;
              const end = s.started_at_unix_ms + len;
              return (
                <div key={s.id} style={{ display: "contents" }}>
                  {head && (
                    <span className="day rise" style={rise(i)}>
                      {d}
                    </span>
                  )}
                  <div className="session glass rise" style={rise(i)}>
                    <span className="session-thumb" style={{ position: "relative" }}>
                      {list.length ? <ClipMedia clip={list[list.length - 1]} /> : <GameArt color={g.color} icon={g.icon} />}
                    </span>
                    <span className="session-info">
                      <span className="game-line">
                        {g.icon ? <img className="game-icon small" src={g.icon} alt="" draggable={false} /> : <span className="dot" style={{ background: g.color }} />}
                        {g.name}
                      </span>
                      <strong className="n">{live ? `Depuis ${hour(s.started_at_unix_ms)}` : `${hour(s.started_at_unix_ms)} → ${hour(end)}`}</strong>
                      {live ? <span className="live">En cours · {span(len)}</span> : <span className="when n">{span(len)}</span>}
                    </span>
                    <span className="session-strip" aria-label={`${plural(list.length, "clip")} dans cette session`}>
                      <span className="rail" />
                      {list.map((c) => {
                        // Le clip finit à sa création : on le place à son milieu.
                        const mid = c.created_at_unix_ms - c.duration_ms / 2 - s.started_at_unix_ms;
                        const at = Math.min(0.98, Math.max(0.02, mid / len));
                        return (
                          <button
                            key={c.id}
                            type="button"
                            className="mark"
                            style={{ left: `${at * 100}%` }}
                            title={`${c.title} · ${hour(c.created_at_unix_ms)} · ${clock(c.duration_ms)}`}
                            aria-label={`Lire ${c.title}`}
                            onClick={() => onOpen(c)}
                          />
                        );
                      })}
                    </span>
                    <span className={`session-count n${list.length ? "" : " none"}`}>{list.length ? plural(list.length, "clip") : "Aucun clip"}</span>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </main>
  );
}
