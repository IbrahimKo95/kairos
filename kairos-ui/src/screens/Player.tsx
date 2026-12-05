// Lecteur : la vidéo, sa frise d'événements, et ce qu'on peut faire du clip.
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useCallback, useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { Confirm } from "../components/Chrome";
import { IconBack, IconCopy, IconEdit, IconExport, IconFolder, IconFullscreen, IconPause, IconPlay, IconTrash, IconVolume } from "../components/Icons";
import { copyClip, exportClip, revealClip, streakBadge } from "../lib/actions";
import { engine, files, type Clip, type EventKind, type GameEvent } from "../lib/engine";
import { clock, day, hour, size } from "../lib/format";
import { game, TRIGGER_LABEL } from "../lib/games";
import { useStore } from "../lib/store";

const EVENT_STYLE: Record<EventKind, { color: string; label: string }> = {
  kill: { color: "#FF8A4C", label: "Kill" },
  death: { color: "#9AA3FF", label: "Mort" },
  assist: { color: "#F5C36B", label: "Assist" },
  objective: { color: "#3DDC97", label: "Objectif" },
  round_end: { color: "#D2D2DA", label: "Fin de manche" },
  match_end: { color: "#F5F5F7", label: "Fin de partie" },
  bookmark: { color: "#F5F5F7", label: "Repère" },
};

/** Pistes audio exposées par WebView2 (`AudioVideoTracks`). */
interface MediaTrack {
  enabled: boolean;
  label: string;
}
type TrackList = ArrayLike<MediaTrack> & { length: number };
type WithTracks = HTMLVideoElement & { audioTracks?: TrackList };

/** Écart toléré entre la vidéo et une piste avant de la recaler (secondes). */
const MAX_DRIFT = 0.08;

/**
 * Lecteur caché qui ne joue qu'une piste du clip. Un élément média ne joue qu'une piste audio à
 * la fois : pour entendre le jeu, Discord et le micro ensemble, chaque piste a le sien, calé sur
 * la vidéo (muette).
 */
function voice(src: string, index: number): HTMLAudioElement {
  const a = new Audio();
  a.preload = "auto";
  a.addEventListener("loadedmetadata", () => {
    const list = (a as HTMLAudioElement & { audioTracks?: TrackList }).audioTracks;
    if (!list) return;
    for (let j = 0; j < list.length; j++) list[j].enabled = j === index;
  });
  a.src = src;
  return a;
}

/** Nom de piste lu dans le fichier, sauf le nom technique par défaut (« SoundHandler »). */
function named(label: string): string {
  return /^(sound|audio)\s*handler$/i.test(label.trim()) ? "" : label.trim();
}

function silence(voices: HTMLAudioElement[]) {
  for (const a of voices) {
    a.pause();
    a.removeAttribute("src");
    a.load();
  }
}

export function PlayerScreen({ clip: opened, onBack }: { clip: Clip; onBack: () => void }) {
  const { clips, status, notify, renameClip, deleteClip } = useStore();
  const clip = clips.find((c) => c.id === opened.id) ?? opened;
  const g = game(clip.game);

  const video = useRef<WithTracks>(null);
  const box = useRef<HTMLDivElement>(null);
  const [playing, setPlaying] = useState(false);
  const [time, setTime] = useState(0);
  const [duration, setDuration] = useState(clip.duration_ms / 1000);
  const [muted, setMuted] = useState(false);
  const [idle, setIdle] = useState(false);
  const [quality, setQuality] = useState("");
  const [events, setEvents] = useState<GameEvent[]>([]);
  const [tracks, setTracks] = useState<MediaTrack[]>([]);
  // Une piste = un lecteur caché (vide si le clip n'a qu'une piste : la vidéo la joue).
  const voices = useRef<HTMLAudioElement[]>([]);
  const tracksNow = useRef(tracks);
  tracksNow.current = tracks;
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(clip.title);
  const [confirming, setConfirming] = useState(false);

  useEffect(() => {
    let alive = true;
    engine.timeline(clip.id).then((t) => alive && setEvents(t.events), () => {});
    return () => {
      alive = false;
    };
  }, [clip.id]);

  // Tête de lecture fluide : rafraîchie à chaque image pendant la lecture.
  useEffect(() => {
    if (!playing) return;
    let raf = 0;
    const loop = () => {
      if (video.current) setTime(video.current.currentTime);
      raf = requestAnimationFrame(loop);
    };
    raf = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(raf);
  }, [playing]);

  // Commandes masquées après 2,5 s sans bouger la souris, pendant la lecture.
  const idleTimer = useRef(0);
  const wake = useCallback(() => {
    setIdle(false);
    window.clearTimeout(idleTimer.current);
    idleTimer.current = window.setTimeout(() => setIdle(true), 2500);
  }, []);
  useEffect(() => () => window.clearTimeout(idleTimer.current), []);

  const toggle = useCallback(() => {
    const v = video.current;
    if (!v) return;
    if (v.paused) void v.play();
    else v.pause();
  }, []);

  const seek = useCallback((seconds: number) => {
    const v = video.current;
    if (!v) return;
    v.currentTime = Math.max(0, Math.min(seconds, v.duration || seconds));
    setTime(v.currentTime);
    for (const a of voices.current) a.currentTime = v.currentTime;
  }, []);

  // Les pistes suivent la vidéo : lecture, pause, et recalage si elles dérivent.
  const follow = useCallback((play: boolean) => {
    const v = video.current;
    if (!v) return;
    for (const a of voices.current) {
      if (Math.abs(a.currentTime - v.currentTime) > MAX_DRIFT) a.currentTime = v.currentTime;
      if (play) void a.play().catch(() => {});
      else a.pause();
    }
  }, []);
  useEffect(() => {
    if (!playing) return;
    const id = window.setInterval(() => {
      const v = video.current;
      if (!v) return;
      for (const a of voices.current) {
        if (Math.abs(a.currentTime - v.currentTime) > MAX_DRIFT) a.currentTime = v.currentTime;
      }
    }, 500);
    return () => window.clearInterval(id);
  }, [playing]);
  useEffect(() => {
    const own = voices;
    return () => {
      silence(own.current);
      own.current = [];
    };
  }, [clip.id]);

  // Son coupé : la vidéo seule, ou toutes les pistes (chacune garde son interrupteur).
  const setMute = useCallback((on: boolean) => {
    const v = video.current;
    if (!v) return;
    setMuted(on);
    if (voices.current.length === 0) {
      v.muted = on;
      return;
    }
    voices.current.forEach((a, i) => (a.muted = on || !tracksNow.current[i]?.enabled));
  }, []);

  const fullscreen = useCallback(async () => {
    const win = getCurrentWindow();
    if (document.fullscreenElement) {
      await document.exitFullscreen();
    } else {
      await win.setFullscreen(true).catch(() => {});
      await box.current?.requestFullscreen().catch(() => {});
    }
  }, []);

  useEffect(() => {
    const sync = () => {
      if (!document.fullscreenElement) void getCurrentWindow().setFullscreen(false).catch(() => {});
    };
    document.addEventListener("fullscreenchange", sync);
    return () => document.removeEventListener("fullscreenchange", sync);
  }, []);

  // Clavier : Espace/K lecture, ←/→ 5 s, J/L 10 s, F plein écran, M son, Échap retour.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (editing || confirming || (e.target as HTMLElement)?.tagName === "INPUT") return;
      const v = video.current;
      if (!v) return;
      switch (e.key) {
        case " ":
        case "k":
          e.preventDefault();
          toggle();
          break;
        case "ArrowLeft":
          seek(v.currentTime - 5);
          break;
        case "ArrowRight":
          seek(v.currentTime + 5);
          break;
        case "j":
          seek(v.currentTime - 10);
          break;
        case "l":
          seek(v.currentTime + 10);
          break;
        case "f":
          void fullscreen();
          break;
        case "m":
          setMute(!muted);
          break;
        case "Escape":
          if (!document.fullscreenElement) onBack();
          break;
        default:
          return;
      }
      wake();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [editing, confirming, toggle, seek, fullscreen, onBack, wake, setMute, muted]);

  const onMeta = () => {
    const v = video.current;
    if (!v) return;
    if (Number.isFinite(v.duration)) setDuration(v.duration);
    if (v.videoHeight) setQuality(`${v.videoWidth}×${v.videoHeight}`);
    const list = v.audioTracks;
    // Clip à une piste (ou lecteur sans pistes séparées) : la vidéo joue le son elle-même.
    if (!list || list.length <= 1) v.muted = muted;
    if (list && list.length > 0) {
      const labels = status?.audio_tracks.length === list.length ? status.audio_tracks : null;
      // Toutes les pistes s'entendent à l'ouverture.
      setTracks(Array.from({ length: list.length }, (_, i) => ({ enabled: true, label: labels?.[i] || named(list[i].label) || `Piste ${i + 1}` })));
      if (list.length > 1 && voices.current.length === 0) {
        v.muted = true;
        voices.current = Array.from({ length: list.length }, (_, i) => {
          const a = voice(v.currentSrc || v.src, i);
          a.muted = muted;
          return a;
        });
      }
    }
    void v.play().catch(() => {});
  };

  const setTrack = (i: number, on: boolean) => {
    const a = voices.current[i];
    if (a) a.muted = muted || !on;
    setTracks((t) => t.map((x, j) => (j === i ? { ...x, enabled: on } : x)));
  };

  const scrubFrom = (e: ReactPointerEvent<HTMLElement>) => {
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    const at = (x: number) => {
      const r = el.getBoundingClientRect();
      seek(((x - r.left) / r.width) * duration);
    };
    at(e.clientX);
    const move = (ev: PointerEvent) => at(ev.clientX);
    const up = () => {
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
  };

  const saveTitle = async () => {
    setEditing(false);
    const title = draft.trim();
    if (title && title !== clip.title) await renameClip(clip, title);
    else setDraft(clip.title);
  };

  const remove = async () => {
    setConfirming(false);
    video.current?.pause();
    if (await deleteClip(clip)) onBack();
  };

  const progress = duration ? Math.min(1, time / duration) : 0;
  const kills = events.filter((e) => e.kind === "kill");
  const badge = streakBadge(Math.max(0, ...kills.map((k) => k.streak ?? 1)));
  const kinds = [...new Set(events.map((e) => e.kind))];
  const ticks = [0, 1 / 3, 2 / 3, 1];

  return (
    <main className="main screen-enter">
      <div className="player-head">
        <button type="button" className="btn icon glass" aria-label="Retour à mes clips" onClick={onBack}>
          <IconBack />
        </button>
        {editing ? (
          <input
            className="title-input"
            value={draft}
            autoFocus
            aria-label="Titre du clip"
            maxLength={120}
            onChange={(e) => setDraft(e.target.value)}
            onBlur={() => void saveTitle()}
            onKeyDown={(e) => {
              if (e.key === "Enter") void saveTitle();
              if (e.key === "Escape") {
                setDraft(clip.title);
                setEditing(false);
              }
            }}
          />
        ) : (
          <h1 title="Double-clic pour renommer" onDoubleClick={() => setEditing(true)}>
            {clip.title}
          </h1>
        )}
        {badge && <span className="chip badge">{badge}</span>}
        <span className="meta n">
          {g.name} · {day(clip.created_at_unix_ms).toLowerCase()} {hour(clip.created_at_unix_ms)}
        </span>
      </div>

      <div className="player-layout">
        <div className="player-col">
          <div ref={box} className={`video-box${idle && playing ? " idle" : ""}`} onMouseMove={wake} onMouseLeave={() => playing && setIdle(true)}>
            <video
              ref={video}
              src={files.src(clip)}
              preload="auto"
              onLoadedMetadata={onMeta}
              onPlay={() => {
                setPlaying(true);
                follow(true);
                wake();
              }}
              onPause={() => {
                setPlaying(false);
                follow(false);
                setIdle(false);
              }}
              onWaiting={() => follow(false)}
              onPlaying={() => follow(true)}
              onSeeked={() => follow(!video.current?.paused)}
              onTimeUpdate={(e) => !playing && setTime(e.currentTarget.currentTime)}
              onClick={toggle}
              onDoubleClick={() => void fullscreen()}
              onError={() => notify("Lecture impossible : le fichier du clip est absent ou abîmé.", "error")}
            />
            <div className="controls glass">
              <button type="button" className="ctrl main" aria-label={playing ? "Pause" : "Lecture"} onClick={toggle}>
                {playing ? <IconPause /> : <IconPlay size={16} />}
              </button>
              <span className="time n">
                {clock(time * 1000)} <span>/ {clock(duration * 1000)}</span>
              </span>
              <div
                className="scrub"
                role="slider"
                aria-label="Position"
                aria-valuemin={0}
                aria-valuemax={Math.round(duration)}
                aria-valuenow={Math.round(time)}
                tabIndex={0}
                onPointerDown={scrubFrom}
              >
                <span className="scrub-track">
                  <span className="scrub-fill" style={{ width: `${progress * 100}%` }} />
                </span>
              </div>
              <button
                type="button"
                className="ctrl"
                aria-label={muted ? "Rétablir le son" : "Couper le son"}
                onClick={() => setMute(!muted)}
              >
                <IconVolume muted={muted} />
              </button>
              <button type="button" className="ctrl" aria-label="Plein écran" onClick={() => void fullscreen()}>
                <IconFullscreen />
              </button>
            </div>
          </div>

          <section aria-label="Frise du clip" className="timeline glass">
            <div className="tl-track" onPointerDown={scrubFrom}>
              <span className="tl-bar">
                <span className="tl-played" style={{ width: `${progress * 100}%` }} />
              </span>
              {events.map((e, i) => {
                const at = Math.min(1, (e.offset_ms ?? 0) / 1000 / (duration || 1));
                const s = EVENT_STYLE[e.kind] ?? EVENT_STYLE.bookmark;
                return (
                  <button
                    key={i}
                    type="button"
                    className="tl-event"
                    title={`${e.label ?? s.label} · ${clock(e.offset_ms ?? 0)}`}
                    aria-label={`${e.label ?? s.label} à ${clock(e.offset_ms ?? 0)}`}
                    style={{ left: `${at * 100}%`, top: 23, background: s.color }}
                    onPointerDown={(ev) => {
                      ev.stopPropagation();
                      seek(Math.max(0, (e.offset_ms ?? 0) / 1000 - 2));
                    }}
                  />
                );
              })}
              <span className="tl-head" style={{ left: `${progress * 100}%` }} />
            </div>
            <div className="tl-scale n" aria-hidden="true">
              {ticks.map((t) => (
                <span key={t} style={{ left: `${t * 100}%` }}>
                  {clock(t * duration * 1000)}
                </span>
              ))}
            </div>
            <div className="tl-legend">
              {kinds.length ? (
                kinds.map((k) => (
                  <span key={k}>
                    <i style={{ background: EVENT_STYLE[k]?.color }} />
                    {EVENT_STYLE[k]?.label ?? k}
                  </span>
                ))
              ) : (
                <span>Aucun événement repéré sur ce clip. Clique sur la frise pour t’y déplacer.</span>
              )}
            </div>
          </section>
        </div>

        <aside className="panel glass">
          <section aria-labelledby="t-infos">
            <h2 id="t-infos">Infos</h2>
            <dl className="facts n">
              <dt>Déclenché</dt>
              <dd>{TRIGGER_LABEL[clip.trigger] ?? clip.trigger}</dd>
              <dt>Durée</dt>
              <dd>{clock(clip.duration_ms)}</dd>
              {quality && (
                <>
                  <dt>Image</dt>
                  <dd>{quality}</dd>
                </>
              )}
              <dt>Taille</dt>
              <dd>{size(clip.size_bytes)}</dd>
            </dl>
          </section>

          <section aria-labelledby="t-audio">
            <h2 id="t-audio">Audio</h2>
            {tracks.length > 1 ? (
              <>
                {tracks.map((t, i) => (
                  <div key={i} className="track-row">
                    <span className="dot" style={{ background: t.enabled ? TRACK_COLORS[i % TRACK_COLORS.length] : "rgba(255,255,255,.18)" }} />
                    <span className="label">{t.label}</span>
                    <button
                      type="button"
                      role="switch"
                      className="switch"
                      aria-checked={t.enabled}
                      aria-label={`Écouter ${t.label}`}
                      onClick={() => setTrack(i, !t.enabled)}
                    />
                  </div>
                ))}
                <p className="hint">Chaque source a sa propre piste : coupe Discord ou ta voix pour réécouter la partie seule.</p>
              </>
            ) : (
              <p className="hint">
                {tracks.length === 1 ? "Une seule piste audio dans ce clip." : "Pistes séparées indisponibles : le lecteur joue la première."}
              </p>
            )}
          </section>

          <div className="panel-actions">
            <div className="pair">
              <button type="button" className="btn primary" onClick={() => void exportClip(clip, notify)}>
                <IconExport />
                Exporter
              </button>
              <button type="button" className="btn" onClick={() => void copyClip(clip, notify)}>
                <IconCopy />
                Copier
              </button>
            </div>
            <button type="button" className="link-row" onClick={() => setEditing(true)}>
              <IconEdit />
              Renommer
            </button>
            <button type="button" className="link-row" onClick={() => void revealClip(clip, notify)}>
              <IconFolder />
              Afficher dans l’Explorateur
            </button>
            <button type="button" className="link-row danger" onClick={() => setConfirming(true)}>
              <IconTrash />
              Supprimer le clip
            </button>
          </div>
        </aside>
      </div>

      {confirming && (
        <Confirm
          title="Supprimer ce clip ?"
          text={`« ${clip.title} » sera supprimé de ton disque. Tu ne pourras pas le récupérer.`}
          action="Supprimer"
          onConfirm={() => void remove()}
          onCancel={() => setConfirming(false)}
        />
      )}
    </main>
  );
}

const TRACK_COLORS = ["#FF8A4C", "#9AA3FF", "#3DDC97", "#F5C36B", "#6CA6E8"];
