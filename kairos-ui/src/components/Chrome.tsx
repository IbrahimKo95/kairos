// Cadre de la fenêtre : fond flouté, barre de titre, barre latérale, toasts, confirmation.
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { supervisor, type Clip } from "../lib/engine";
import { clock } from "../lib/format";
import { game } from "../lib/games";
import { useStore } from "../lib/store";
import { useThumb } from "../lib/thumbs";
import { IconCheck, IconClips, IconGames, IconSessions, IconSettings, Logo } from "./Icons";

export type ScreenId = "clips" | "sessions" | "games" | "settings";

/** L'image du clip à l'honneur, très floutée, derrière toute la fenêtre. */
export function Backdrop({ clip }: { clip: Clip | null }) {
  const thumb = useThumb(clip, true, true);
  const color = game(clip?.game).color;
  return (
    <>
      <div className="backdrop" aria-hidden="true">
        {thumb && thumb !== "video" ? (
          <img src={thumb} alt="" style={{ width: "100%", height: "100%", objectFit: "cover" }} />
        ) : (
          <div
            className="scene"
            style={{ background: `radial-gradient(60% 60% at 70% 30%, ${color} 0%, transparent 70%), radial-gradient(50% 60% at 20% 80%, #FF8A4C 0%, transparent 70%), #1a0f1f` }}
          />
        )}
      </div>
      <span className="backdrop-veil" aria-hidden="true" />
    </>
  );
}

export function TitleBar() {
  const win = () => getCurrentWindow();
  return (
    <div className="titlebar">
      <div className="titlebar-drag" data-tauri-drag-region onDoubleClick={() => void win().toggleMaximize()} />
      <button type="button" className="winbtn" aria-label="Réduire" onClick={() => void win().minimize()}>
        <svg viewBox="0 0 12 12" width="11" height="11" aria-hidden="true">
          <path d="M1 6h10" stroke="currentColor" strokeWidth="1" />
        </svg>
      </button>
      <button type="button" className="winbtn" aria-label="Agrandir" onClick={() => void win().toggleMaximize()}>
        <svg viewBox="0 0 12 12" width="11" height="11" aria-hidden="true">
          <rect x="1.5" y="1.5" width="9" height="9" rx="1.5" fill="none" stroke="currentColor" strokeWidth="1" />
        </svg>
      </button>
      <button type="button" className="winbtn close" aria-label="Fermer" onClick={() => void win().close()}>
        <svg viewBox="0 0 12 12" width="11" height="11" aria-hidden="true">
          <path d="M1.5 1.5l9 9M10.5 1.5l-9 9" stroke="currentColor" strokeWidth="1" />
        </svg>
      </button>
    </div>
  );
}

const NAV: { id: ScreenId; label: string; icon: ReactNode }[] = [
  { id: "clips", label: "Mes clips", icon: <IconClips /> },
  { id: "sessions", label: "Sessions", icon: <IconSessions /> },
  { id: "games", label: "Jeux", icon: <IconGames /> },
  { id: "settings", label: "Réglages", icon: <IconSettings /> },
];

const RING = 2 * Math.PI * 46;

/** 120 000 → « les 2 dernières minutes », 45 000 → « les 45 dernières secondes ». */
export function windowLabel(ms: number): string {
  const s = Math.round(ms / 1000);
  if (s >= 60 && s % 60 === 0) return s === 60 ? "la dernière minute" : `les ${s / 60} dernières minutes`;
  return `les ${s} dernières secondes`;
}

/** Vrai un court instant quand un clip vient d'être gardé (pas au chargement de la liste). */
function useClipFlash(latest: Clip | undefined): boolean {
  const [flash, setFlash] = useState(false);
  const seen = useRef(latest?.id);
  useEffect(() => {
    if (!latest || latest.id === seen.current) return;
    seen.current = latest.id;
    if (Date.now() - latest.created_at_unix_ms < 15_000) setFlash(true);
  }, [latest]);
  useEffect(() => {
    if (!flash) return;
    const t = window.setTimeout(() => setFlash(false), 1100);
    return () => window.clearTimeout(t);
  }, [flash]);
  return flash;
}

function RecCard() {
  const { connected, status, saving, saveClip, hotkey, engineState, clips } = useStore();
  const flash = useClipFlash(clips[0]);
  const recording = !!status?.recording;
  const windowMs = status?.buffer_window_ms ?? 0;
  const available = Math.min(status?.buffer_available_ms ?? 0, windowMs);
  const ratio = windowMs ? available / windowMs : 0;
  const g = status?.session?.game ? game(status.session.game) : null;

  let title = "Moteur arrêté";
  let detail = "Rien n’est enregistré pour l’instant";
  if (!connected && engineState?.phase === "starting") {
    title = "Démarrage…";
    detail = "Le moteur se lance";
  } else if (connected && !recording) {
    title = "Démarrage…";
    detail = "La capture se prépare";
  } else if (connected) {
    title = g ? `${g.name}` : "Enregistrement en cours";
    detail = status?.match_recording
      ? "Partie enregistrée en entier"
      : ratio < 1
        ? "La mémoire se remplit"
        : `Garde en continu ${windowLabel(windowMs)}`;
  }

  return (
    <div className={`rec-card${flash ? " flash" : ""}`}>
      <div className="rec-ring">
        <svg viewBox="0 0 104 104" width="104" height="104" aria-hidden="true">
          <circle cx="52" cy="52" r="46" fill="none" stroke="rgba(255,255,255,.1)" strokeWidth="6" />
          <circle
            className="progress"
            cx="52"
            cy="52"
            r="46"
            fill="none"
            stroke={recording ? "#FF8A4C" : "rgba(255,255,255,.18)"}
            strokeWidth="6"
            strokeLinecap="round"
            strokeDasharray={RING}
            strokeDashoffset={RING * (1 - ratio)}
            transform="rotate(-90 52 52)"
          />
        </svg>
        <span className="rec-ring-label">
          <span className="rec-ring-time n">{clock(available)}</span>
          <span className={`rec-pill${recording ? "" : " off"}`}>
            <span className="rec-dot" />
            {recording ? "REC" : connected ? "PRÊT" : "ARRÊT"}
          </span>
        </span>
      </div>
      <span className="rec-text" role="status">
        <strong className="rec-title">
          {connected && recording && g?.icon && <img className="game-icon small" src={g.icon} alt="" draggable={false} />}
          {title}
        </strong>
        <span>{detail}</span>
      </span>
      <button type="button" className="btn primary clip-btn" disabled={!recording || saving} onClick={() => void saveClip()}>
        {saving ? "Enregistrement…" : "Clipper"}
        {hotkey.length > 0 && <span className="kbd">{hotkey.join(" ")}</span>}
      </button>
    </div>
  );
}

export function Sidebar({ current, onNavigate }: { current: ScreenId; onNavigate: (s: ScreenId) => void }) {
  return (
    <aside className="sidebar glass">
      <button type="button" className="brand" onClick={() => onNavigate("clips")}>
        <Logo />
        Kairos
      </button>
      <nav className="nav" aria-label="Navigation principale">
        <span className="nav-pill" aria-hidden="true" style={{ "--nav-i": Math.max(0, NAV.findIndex((n) => n.id === current)) } as CSSProperties} />
        {NAV.map((n) => (
          <button
            key={n.id}
            type="button"
            className="nav-item"
            aria-current={current === n.id ? "page" : undefined}
            onClick={() => onNavigate(n.id)}
          >
            {n.icon}
            {n.label}
          </button>
        ))}
      </nav>
      <RecCard />
    </aside>
  );
}

export function Toasts() {
  const { toasts } = useStore();
  return (
    <div className="toasts" aria-live="polite">
      {toasts.map((t) => (
        <div key={t.id} className={`toast ${t.tone}`}>
          {t.tone === "ok" && <IconCheck />}
          {t.text}
        </div>
      ))}
    </div>
  );
}

/** État du moteur quand il ne tourne pas (ou démarre, ou s'arrête), avec de quoi le relancer. */
export function OfflineBanner() {
  const { connected, engineState, controlEngine, notify } = useStore();
  const phase = engineState?.phase ?? "idle";
  if (phase === "starting" || phase === "stopping") {
    return (
      <div className="offline glass" role="status">
        <span className="dot busy" />
        <span className="offline-text">
          <strong>{phase === "starting" ? "Démarrage du moteur Kairos…" : "Arrêt du moteur Kairos…"}</strong>
          {phase === "starting" ? "L’enregistrement reprend dans quelques secondes." : "Le clip en cours d’écriture est terminé avant l’arrêt."}
        </span>
      </div>
    );
  }
  if (connected) return null;

  const revealLog = () => supervisor.revealLog().catch(() => notify("Pas encore de journal.", "info"));
  let title = "Le moteur Kairos ne tourne pas.";
  let text = "Tes clips sont en sécurité sur ton disque : ils réapparaissent ici dès qu’il redémarre.";
  let action = "Démarrer";
  if (phase === "missing") {
    title = "Moteur Kairos introuvable.";
    text = "Il est installé avec l’application : réinstalle Kairos pour le remettre.";
    action = "Réessayer";
  } else if (phase === "crashed") {
    title = "Le moteur Kairos s’est arrêté.";
    text = engineState?.detail ?? "Il s’est arrêté sans prévenir.";
    action = "Redémarrer";
  }
  return (
    <div className="offline glass" role="status">
      <span className="dot" />
      <span className="offline-text">
        <strong>{title}</strong>
        <span className={phase === "crashed" ? "offline-detail" : undefined}>{text}</span>
      </span>
      {phase === "crashed" && engineState?.log && (
        <button type="button" className="btn small" onClick={() => void revealLog()}>
          Voir le journal
        </button>
      )}
      <button type="button" className="btn small primary" onClick={() => void controlEngine("start")}>
        {action}
      </button>
    </div>
  );
}

export function Confirm({
  title,
  text,
  action,
  onConfirm,
  onCancel,
}: {
  title: string;
  text: string;
  action: string;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  return (
    <div className="confirm-backdrop" onClick={onCancel} onKeyDown={(e) => e.key === "Escape" && onCancel()}>
      <div className="confirm glass" role="alertdialog" aria-modal="true" aria-labelledby="confirm-title" onClick={(e) => e.stopPropagation()}>
        <h2 id="confirm-title">{title}</h2>
        <p>{text}</p>
        <div className="pair">
          <button type="button" className="btn" onClick={onCancel} autoFocus>
            Annuler
          </button>
          <button type="button" className="btn primary" onClick={onConfirm}>
            {action}
          </button>
        </div>
      </div>
    </div>
  );
}
