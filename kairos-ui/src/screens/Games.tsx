// « Jeux » : les jeux reconnus sur ce PC (aucune liste écrite à la main), leurs clips, les
// parties enregistrées en entier (au choix, par jeu) et la règle d'auto-clip.
import { useMemo } from "react";
import { ClipMedia, GameArt } from "../components/ClipMedia";
import { OfflineBanner } from "../components/Chrome";
import type { Clip, EngineConfig } from "../lib/engine";
import { ago, plural, rise } from "../lib/format";
import { game, type GameInfo } from "../lib/games";
import { useStore } from "../lib/store";
import { gigabytesPerHour } from "./Settings";

const STREAKS: [number, string][] = [
  [2, "Double"],
  [3, "Triple"],
  [4, "Quadra"],
  [5, "Ace"],
];
const PRE: number[] = [5, 10, 15, 20, 30];
const POST: number[] = [2, 3, 5, 8];

export function GamesScreen({ onShowClips }: { onShowClips: (clip: Clip) => void }) {
  const { clips, games, connected, settings, updateConfig, status } = useStore();
  const policy = settings?.config.auto_clip ?? null;
  const whole = new Set(settings?.config.matches?.record ?? []);
  const perHour = settings ? gigabytesPerHour(settings.config) : null;
  const liveGame = status?.match_recording ? (status.session?.game ?? null) : null;
  // Appliqué tout de suite, même à la partie en cours.
  const setWhole = (id: string, on: boolean) =>
    void updateConfig((c) => {
      const list = new Set(c.matches?.record ?? []);
      if (on) list.add(id);
      else list.delete(id);
      c.matches = { record: [...list] };
    });

  // Jeux reconnus et jeux qui ont des clips, du plus récemment joué au plus ancien.
  const cards = useMemo(() => {
    const ids = new Set([...games.map((g) => g.id), ...clips.map((c) => c.game).filter((g): g is string => !!g)]);
    const seen = (id: string) => games.find((g) => g.id === id)?.last_seen_unix_ms ?? 0;
    return [...ids]
      .map((id) => {
        const list = clips.filter((c) => c.game === id);
        return { info: game(id), clips: list, played: seen(id), last: Math.max(seen(id), list[0]?.created_at_unix_ms ?? 0) };
      })
      .sort((a, b) => b.last - a.last);
  }, [clips, games]);

  // Enregistré dans kairos.toml et appliqué tout de suite par le moteur.
  const update = (patch: Partial<EngineConfig["auto_clip"]>) => updateConfig((c) => void Object.assign(c.auto_clip, patch));

  return (
    <main className="main screen-enter">
      <div className="head">
        <h1>Jeux</h1>
        <span className="sub">Tes clips rangés par jeu, les parties à garder en entier, et quand Kairos clippe tout seul.</span>
      </div>

      <OfflineBanner />

      <div className="scroll">
        {cards.length ? (
          <div className="games">
            {cards.map(({ info, clips: list, played }, i) => (
              <GameCard
                key={info.id}
                index={i}
                info={info}
                clips={list}
                lastPlayed={played}
                onShowClips={onShowClips}
                whole={whole.has(info.id)}
                live={liveGame === info.id}
                perHour={perHour}
                onWhole={connected && settings ? (on) => setWhole(info.id, on) : undefined}
              />
            ))}
          </div>
        ) : (
          <div className="empty glass">
            <h2>Aucun jeu pour l’instant</h2>
            <p>Lance n’importe quel jeu : Kairos le reconnaît tout seul, avec son nom et son icône, et range tes clips à son nom.</p>
          </div>
        )}

        <section className="settings-body glass" style={{ flex: "none", overflow: "visible" }} aria-labelledby="t-auto">
          <h2 id="t-auto">Auto-clip</h2>
          {policy ? (
            <>
              <div className="row">
                <span className="row-text">
                  <strong>Clipper tout seul</strong>
                  <span>Kairos garde l’action sans que tu appuies sur le raccourci.</span>
                </span>
                <button type="button" role="switch" className="switch" aria-checked={policy.enabled} aria-label="Auto-clip" onClick={() => void update({ enabled: !policy.enabled })} />
              </div>
              <div className="row" style={{ opacity: policy.enabled ? 1 : 0.45 }}>
                <span className="row-text">
                  <strong>À partir du</strong>
                  <span>Nombre de kills rapprochés qui déclenche un clip.</span>
                </span>
                <div role="group" aria-label="Seuil d’auto-clip" className="seg flat">
                  {STREAKS.map(([n, label]) => (
                    <button key={n} type="button" aria-pressed={policy.min_streak === n} disabled={!policy.enabled} onClick={() => void update({ min_streak: n })}>
                      {label}
                    </button>
                  ))}
                </div>
              </div>
              <div className="row" style={{ opacity: policy.enabled ? 1 : 0.45 }}>
                <span className="row-text">
                  <strong>Objectifs</strong>
                  <span>Baron, dragon, bombe posée ou désamorcée…</span>
                </span>
                <button
                  type="button"
                  role="switch"
                  className="switch"
                  aria-checked={policy.on_objectives}
                  aria-label="Clipper les objectifs"
                  disabled={!policy.enabled}
                  onClick={() => void update({ on_objectives: !policy.on_objectives })}
                />
              </div>
              <div className="row" style={{ opacity: policy.enabled ? 1 : 0.45 }}>
                <span className="row-text">
                  <strong>Avant l’action</strong>
                  <span>Ce qui est gardé avant le premier kill.</span>
                </span>
                <Seconds values={PRE} value={policy.pre_roll_seconds} disabled={!policy.enabled} onPick={(v) => void update({ pre_roll_seconds: v })} />
              </div>
              <div className="row" style={{ opacity: policy.enabled ? 1 : 0.45 }}>
                <span className="row-text">
                  <strong>Après l’action</strong>
                  <span>Pour voir la fin de l’action.</span>
                </span>
                <Seconds values={POST} value={policy.post_roll_seconds} disabled={!policy.enabled} onPick={(v) => void update({ post_roll_seconds: v })} />
              </div>
              <p className="note">La détection des kills à l’image et par les API des jeux arrive dans une prochaine version : d’ici là, l’auto-clip ne se déclenche que sur les événements envoyés au moteur.</p>
            </>
          ) : (
            <p className="note">{connected ? "Chargement…" : "Démarre le moteur pour régler l’auto-clip."}</p>
          )}
        </section>
      </div>
    </main>
  );
}

function Seconds({ values, value, disabled, onPick }: { values: number[]; value: number; disabled: boolean; onPick: (v: number) => void }) {
  const list = values.includes(value) ? values : [...values, value].sort((a, b) => a - b);
  return (
    <div role="group" className="seg flat small">
      {list.map((v) => (
        <button key={v} type="button" aria-pressed={v === value} disabled={disabled} onClick={() => onPick(v)}>
          {v} s
        </button>
      ))}
    </div>
  );
}

function GameCard({
  info,
  index,
  clips,
  lastPlayed,
  onShowClips,
  whole,
  live,
  perHour,
  onWhole,
}: {
  info: GameInfo;
  index: number;
  clips: Clip[];
  lastPlayed: number;
  onShowClips: (clip: Clip) => void;
  whole: boolean;
  live: boolean;
  perHour: number | null;
  onWhole?: (on: boolean) => void;
}) {
  const latest = clips[0];
  const wholeHelp = live
    ? "Enregistrement en cours"
    : whole
      ? "Du lancement du jeu à sa fermeture"
      : perHour
        ? `Environ ${Math.max(1, Math.round(perHour))} Go par heure de jeu`
        : "Du lancement du jeu à sa fermeture";
  return (
    <div className="game-card glass rise" style={rise(index)}>
      <span className="game-art">
        {latest ? <ClipMedia clip={latest} /> : <GameArt color={info.color} icon={info.icon} />}
        <span className="count n">{clips.length ? plural(clips.length, "clip") : "Aucun clip"}</span>
        <span className="name">
          {info.icon && <img className="game-icon" src={info.icon} alt="" draggable={false} />}
          {info.name}
        </span>
      </span>
      <div className="game-rows">
        <div className="game-row">
          Dernier clip
          <span style={{ color: "var(--text)", fontWeight: 600 }}>{latest ? ago(latest.created_at_unix_ms) : "—"}</span>
        </div>
        <div className="game-row">
          Dernière partie
          <span style={{ color: "var(--text)", fontWeight: 600 }}>{lastPlayed ? ago(lastPlayed) : "—"}</span>
        </div>
        <div className="game-row">
          <span className="game-row-text">
            Chaque partie en entier
            <small className={live ? "live" : undefined}>
              {live && <span className="live-dot" aria-hidden="true" />}
              {wholeHelp}
            </small>
          </span>
          <button
            type="button"
            role="switch"
            className="switch"
            aria-checked={whole}
            aria-label={`Enregistrer chaque partie de ${info.name} en entier`}
            disabled={!onWhole}
            onClick={() => onWhole?.(!whole)}
          />
        </div>
        <div className="game-row">
          <button type="button" className="link-row" style={{ padding: 0 }} disabled={!latest} onClick={() => latest && onShowClips(latest)}>
            {latest ? "Voir le dernier clip →" : "Joue une partie pour le remplir"}
          </button>
        </div>
      </div>
    </div>
  );
}
