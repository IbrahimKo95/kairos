// « Réglages » : chaque changement est validé et enregistré tout de suite par le moteur
// (kairos.toml). Le raccourci et l'auto-clip s'appliquent aussitôt ; capture, audio, mémoire et
// dossier au redémarrage du moteur (bandeau, ou onglet « Moteur »).
import { useEffect, useState, type ReactNode } from "react";
import { OfflineBanner } from "../components/Chrome";
import { IconFolder } from "../components/Icons";
import { desktop, files, supervisor, type EngineConfig } from "../lib/engine";
import { useDesktop } from "../lib/desktop";
import { onboarding } from "../lib/onboarding";
import { size } from "../lib/format";
import { useStore } from "../lib/store";

type Tab = "rec" | "keys" | "audio" | "store" | "windows" | "engine";
const TABS: [Tab, string][] = [
  ["rec", "Enregistrement"],
  ["keys", "Raccourcis"],
  ["audio", "Audio"],
  ["store", "Stockage et partage"],
  ["windows", "Windows"],
  ["engine", "Moteur"],
];
const TRACK_COLORS = ["#FF8A4C", "#9AA3FF", "#3DDC97", "#F5C36B", "#6CA6E8"];

type Update = (change: (c: EngineConfig) => void) => Promise<boolean>;

export function SettingsScreen() {
  const { settings, updateConfig, connected, engineState, controlEngine } = useStore();
  const busy = engineState?.phase === "starting" || engineState?.phase === "stopping";
  const [tab, setTab] = useState<Tab>("rec");
  const config = settings?.config;

  return (
    <main className="main screen-enter">
      <div className="head">
        <h1>Réglages</h1>
      </div>
      <OfflineBanner />
      {connected && !busy && settings?.restart_required && (
        <div className="offline glass" role="status">
          <span className="dot" style={{ background: "var(--amber)", boxShadow: "0 0 0 4px rgba(255,138,76,.2)" }} />
          <span className="offline-text">
            <strong>Changements enregistrés.</strong>
            Redémarre le moteur pour les appliquer : l’enregistrement s’interrompt quelques secondes.
          </span>
          <button type="button" className="btn small primary" onClick={() => void controlEngine("restart")}>
            Redémarrer maintenant
          </button>
        </div>
      )}
      <div className="settings">
        <nav aria-label="Sections des réglages" className="settings-nav glass">
          {TABS.map(([id, label]) => (
            <button key={id} type="button" aria-pressed={tab === id} onClick={() => setTab(id)}>
              {label}
            </button>
          ))}
        </nav>
        <section className="settings-body glass" aria-label={TABS.find((t) => t[0] === tab)?.[1]}>
          {tab === "engine" ? (
            <Engine />
          ) : tab === "windows" ? (
            <WindowsTab />
          ) : !config ? (
            <p className="note">{connected ? "Chargement des réglages…" : "Démarre le moteur Kairos pour voir et changer tes réglages."}</p>
          ) : (
            <>
              {tab === "rec" && <Recording config={config} update={updateConfig} />}
              {tab === "keys" && <Keys config={config} update={updateConfig} />}
              {tab === "audio" && <Audio config={config} update={updateConfig} />}
              {tab === "store" && <Storage config={config} update={updateConfig} />}
              <p className="note">
                Enregistré dans <code>{settings.path}</code>
              </p>
            </>
          )}
        </section>
      </div>
    </main>
  );
}

function Row({ title, help, children }: { title: string; help: ReactNode; children: ReactNode }) {
  return (
    <div className="row">
      <span className="row-text">
        <strong>{title}</strong>
        <span>{help}</span>
      </span>
      {children}
    </div>
  );
}

function Choice<T extends number>({ options, value, onPick, label, disabled }: { options: [T, string][]; value: T; onPick: (v: T) => void; label: string; disabled?: (v: T) => boolean }) {
  return (
    <div role="group" aria-label={label} className="seg flat">
      {options.map(([v, text]) => (
        <button key={v} type="button" aria-pressed={v === value} disabled={disabled?.(v)} onClick={() => v !== value && onPick(v)}>
          {text}
        </button>
      ))}
    </div>
  );
}

function Switch({ on, label, onChange, disabled }: { on: boolean; label: string; onChange: (on: boolean) => void; disabled?: boolean }) {
  return <button type="button" role="switch" className="switch" aria-checked={on} aria-label={label} disabled={disabled} onClick={() => onChange(!on)} />;
}

/** Débit vidéo approximatif (kbit/s) quand il est automatique, pour estimer la mémoire. */
export function estimatedKbps(c: EngineConfig): number {
  if (c.video.bitrate_kbps) return c.video.bitrate_kbps;
  const height = c.video.max_height || 1440;
  const pixels = ((height * 16) / 9) * height;
  return Math.round((pixels * c.video.fps * 0.1) / 1000);
}

/** Mémoire à réserver pour `seconds` de vidéo et d'audio, avec 25 % de marge. */
function memoryFor(c: EngineConfig, seconds: number): number {
  const audio = c.audio.enabled ? (c.audio.apps.filter((a) => a.enabled).length + (c.audio.microphone ? 1 : 0)) * c.audio.bitrate_kbps : 0;
  return Math.ceil(((estimatedKbps(c) + audio) * seconds * 1.25) / 8 / 1000);
}

/** Place prise sur le disque par une heure de partie enregistrée en entier, en Go. */
export function gigabytesPerHour(c: EngineConfig): number {
  const audio = c.audio.enabled ? (c.audio.apps.filter((a) => a.enabled).length + (c.audio.microphone ? 1 : 0)) * c.audio.bitrate_kbps : 0;
  return ((estimatedKbps(c) + audio) * 3600) / 8 / 1_000_000;
}

/** Garde le plafond mémoire du buffer assez haut pour la durée et la qualité choisies. */
export function fitMemory(c: EngineConfig) {
  c.buffer.max_memory_mb = Math.min(16_384, Math.max(512, memoryFor(c, c.buffer.seconds)));
  c.clips.default_length_seconds = Math.min(c.clips.default_length_seconds, c.buffer.seconds);
}

const DURATIONS: [number, string][] = [
  [30, "30 s"],
  [60, "1 min"],
  [120, "2 min"],
  [300, "5 min"],
];
const CLIP_LENGTHS: [number, string][] = [
  [15, "15 s"],
  [30, "30 s"],
  [60, "1 min"],
  [120, "2 min"],
];
const HEIGHTS: [number, string][] = [
  [720, "720p"],
  [1080, "1080p"],
  [1440, "1440p"],
  [0, "Écran"],
];
const FPS: [number, string][] = [
  [30, "30"],
  [60, "60"],
  [120, "120"],
];
const BITRATES: [number, string][] = [
  [0, "Auto"],
  [8000, "8"],
  [12000, "12"],
  [20000, "20"],
  [35000, "35"],
];

function Recording({ config: c, update }: { config: EngineConfig; update: Update }) {
  const mo = memoryFor(c, c.buffer.seconds);
  return (
    <>
      <h2>Enregistrement</h2>
      <Row title="Durée gardée en mémoire" help={`Environ ${mo} Mo de RAM ; rien n’est écrit sur le disque tant que tu ne clippes pas.`}>
        <Choice
          label="Durée gardée en mémoire"
          options={DURATIONS}
          value={c.buffer.seconds}
          onPick={(v) =>
            void update((n) => {
              n.buffer.seconds = v;
              fitMemory(n);
            })
          }
        />
      </Row>
      <Row title="Durée d’un clip" help="Ce que garde le raccourci ou le bouton Clipper.">
        <Choice
          label="Durée d’un clip"
          options={CLIP_LENGTHS}
          value={c.clips.default_length_seconds}
          disabled={(v) => v > c.buffer.seconds}
          onPick={(v) => void update((n) => void (n.clips.default_length_seconds = v))}
        />
      </Row>
      <Row title="Qualité" help="Hauteur de la vidéo ; jamais plus que ton écran.">
        <Choice
          label="Qualité"
          options={HEIGHTS}
          value={c.video.max_height}
          onPick={(v) =>
            void update((n) => {
              n.video.max_height = v;
              fitMemory(n);
            })
          }
        />
      </Row>
      <Row title="Images par seconde" help="60 convient à presque tout ; 120 pour les jeux très rapides, si ta carte suit.">
        <Choice
          label="Images par seconde"
          options={FPS}
          value={c.video.fps}
          onPick={(v) =>
            void update((n) => {
              n.video.fps = v;
              fitMemory(n);
            })
          }
        />
      </Row>
      <Row title="Débit (Mbit/s)" help="Plus haut, c’est plus net, mais les clips et la mémoire grossissent. Auto s’adapte à la qualité.">
        <Choice
          label="Débit vidéo"
          options={BITRATES}
          value={c.video.bitrate_kbps}
          onPick={(v) =>
            void update((n) => {
              n.video.bitrate_kbps = v;
              fitMemory(n);
            })
          }
        />
      </Row>
      <Row title="Encodage" help="Kairos utilise l’encodeur de ta carte graphique, quelle que soit sa marque (NVIDIA, AMD ou Intel), pour laisser ton processeur au jeu ; l’encodage logiciel ne sert que s’il n’y en a pas.">
        <span className="chip muted">Automatique</span>
      </Row>
    </>
  );
}

/** Touche du clavier → nom attendu par le moteur (« F8 », « K », « 5 », « PageUp »…). */
function keyName(e: KeyboardEvent): string | null {
  if (/^F([1-9]|1\d|2[0-4])$/.test(e.key)) return e.key;
  if (/^Key[A-Z]$/.test(e.code)) return e.code.slice(3);
  if (/^Digit\d$/.test(e.code)) return e.code.slice(5);
  const named: Record<string, string> = {
    Insert: "Insert",
    Delete: "Delete",
    Home: "Home",
    End: "End",
    PageUp: "PageUp",
    PageDown: "PageDown",
    Pause: "Pause",
    ScrollLock: "ScrollLock",
  };
  return named[e.key] ?? null;
}

/** Capture la prochaine combinaison pressée et en fait le raccourci de sauvegarde. */
export function useHotkeyCapture(update: Update): [boolean, (on: boolean | ((l: boolean) => boolean)) => void] {
  const { notify } = useStore();
  const [listening, setListening] = useState(false);

  useEffect(() => {
    if (!listening) return;
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") return setListening(false);
      if (["Control", "Alt", "Shift", "Meta", "AltGraph"].includes(e.key)) return;
      const key = keyName(e);
      if (!key) return notify("Cette touche ne peut pas servir de raccourci. Essaie une touche F, une lettre ou un chiffre.", "error");
      const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Win"].filter(Boolean) as string[];
      if (/^[A-Z0-9]$/.test(key) && !(e.ctrlKey || e.altKey || e.metaKey)) {
        return notify("Une lettre ou un chiffre doit être combiné avec Ctrl ou Alt, sinon la touche n’arrive plus au jeu.", "error");
      }
      setListening(false);
      const combo = [...mods, key].join("+");
      void update((n) => void (n.hotkeys.save_clip = combo)).then((ok) => ok && notify(`Raccourci : ${combo.replaceAll("+", " ")}`, "ok"));
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [listening, notify, update]);

  return [listening, setListening];
}

function Keys({ config: c, update }: { config: EngineConfig; update: Update }) {
  const [listening, setListening] = useHotkeyCapture(update);
  const keys = c.hotkeys.save_clip.trim() ? c.hotkeys.save_clip.split("+") : [];

  return (
    <>
      <h2>Raccourcis</h2>
      <Row title="Clipper" help={listening ? "Appuie sur la combinaison voulue (Échap pour annuler)." : "Garde les dernières secondes, même en plein jeu. Le changement s’applique tout de suite."}>
        <span className="keys">
          {listening ? (
            <span className="key" style={{ borderColor: "var(--amber)", color: "var(--amber)" }}>
              …
            </span>
          ) : keys.length ? (
            keys.map((k) => (
              <span key={k} className="key">
                {k}
              </span>
            ))
          ) : (
            <span className="chip muted">Désactivé</span>
          )}
          <button type="button" className="btn" style={{ height: 38, marginLeft: 8 }} onClick={() => setListening((l) => !l)}>
            {listening ? "Annuler" : "Modifier"}
          </button>
          {keys.length > 0 && !listening && (
            <button type="button" className="btn" style={{ height: 38 }} onClick={() => void update((n) => void (n.hotkeys.save_clip = ""))}>
              Désactiver
            </button>
          )}
        </span>
      </Row>
    </>
  );
}

const AUDIO_BITRATES: [number, string][] = [
  [96, "96"],
  [128, "128"],
  [160, "160"],
  [192, "192"],
];

function Audio({ config: c, update }: { config: EngineConfig; update: Update }) {
  return (
    <>
      <h2>Audio</h2>
      <Row title="Enregistrer le son" help="Chaque source a sa propre piste : tu choisis lesquelles écouter ou garder ensuite.">
        <Switch on={c.audio.enabled} label="Enregistrer le son" onChange={(on) => void update((n) => void (n.audio.enabled = on))} />
      </Row>
      <div style={{ opacity: c.audio.enabled ? 1 : 0.45 }}>
        {c.audio.apps.map((app, i) => (
          <div key={`${app.name}-${i}`} className="row">
            <span className="dot" style={{ width: 12, height: 12, background: app.enabled ? TRACK_COLORS[i % TRACK_COLORS.length] : "rgba(255,255,255,.18)" }} />
            <span className="row-text">
              <strong>{app.name}</strong>
              <span>{app.processes.join(", ")}</span>
            </span>
            <Switch
              on={app.enabled}
              label={`Piste ${app.name}`}
              disabled={!c.audio.enabled}
              onChange={(on) => void update((n) => void (n.audio.apps[i].enabled = on))}
            />
          </div>
        ))}
        <div className="row">
          <span className="dot" style={{ width: 12, height: 12, background: c.audio.microphone ? "#F5C36B" : "rgba(255,255,255,.18)" }} />
          <span className="row-text">
            <strong>Micro</strong>
            <span>Ta voix, sur sa propre piste. Windows indique alors que le micro est utilisé.</span>
          </span>
          <Switch on={c.audio.microphone} label="Piste micro" disabled={!c.audio.enabled} onChange={(on) => void update((n) => void (n.audio.microphone = on))} />
        </div>
        <Row title="Qualité du son (kbit/s)" help="Par piste. 160 est transparent pour presque tout le monde.">
          <Choice label="Débit audio" options={AUDIO_BITRATES} value={c.audio.bitrate_kbps} onPick={(v) => void update((n) => void (n.audio.bitrate_kbps = v))} />
        </Row>
      </div>
    </>
  );
}

function Storage({ config: c, update }: { config: EngineConfig; update: Update }) {
  const { clips } = useStore();
  const used = clips.reduce((t, x) => t + x.size_bytes, 0);
  const pick = async () => {
    const dir = await files.pickFolder(c.clips.directory).catch(() => null);
    if (dir && dir !== c.clips.directory) await update((n) => void (n.clips.directory = dir));
  };
  return (
    <>
      <h2>Stockage et partage</h2>
      <Row title="Dossier des clips" help={<span style={{ userSelect: "text" }}>{c.clips.directory}</span>}>
        <button type="button" className="btn" onClick={() => void pick()}>
          <IconFolder />
          Changer
        </button>
      </Row>
      <Row title="Espace utilisé" help={`${clips.length} clip${clips.length > 1 ? "s" : ""}, rangés par jeu puis par jour`}>
        <span className="value n">{size(used)}</span>
      </Row>
      <Row title="Partager un clip" help="« Copier » met la vidéo dans le presse-papiers : colle-la directement dans Discord. Le lien de partage arrivera avec le serveur de partage.">
        <span className="chip muted">Lien : bientôt</span>
      </Row>
    </>
  );
}

function Engine() {
  const { connected, status, engineState, controlEngine, notify } = useStore();
  const phase = engineState?.phase ?? "idle";
  const busy = phase === "starting" || phase === "stopping";
  const state = busy
    ? phase === "starting"
      ? "Démarrage…"
      : "Arrêt…"
    : connected
      ? status?.recording
        ? `En marche : enregistre en continu (${status.resolution ?? "?"}${status.fps ? `, ${status.fps} i/s` : ""})`
        : "En marche, en attente de la capture"
      : phase === "crashed"
        ? `Arrêté sur une erreur : ${engineState?.detail ?? "inconnue"}`
        : phase === "missing"
          ? "Introuvable : réinstalle Kairos"
          : "Arrêté : rien n’est enregistré";
  const revealLog = () => supervisor.revealLog().catch(() => notify("Pas encore de journal : il est créé quand l’application lance le moteur.", "info"));
  return (
    <>
      <h2>Moteur</h2>
      <Row title="Moteur Kairos" help={state}>
        <span style={{ display: "flex", gap: 8 }}>
          {connected ? (
            <>
              <button type="button" className="btn" disabled={busy} onClick={() => void controlEngine("restart")}>
                Redémarrer
              </button>
              <button type="button" className="btn danger" disabled={busy} onClick={() => void controlEngine("stop")}>
                Arrêter
              </button>
            </>
          ) : (
            <button type="button" className="btn primary" disabled={busy} onClick={() => void controlEngine("start")}>
              Démarrer
            </button>
          )}
        </span>
      </Row>
      <Row title="Présentation" help="Les premiers pas : raccourci, qualité, son et dossier des clips.">
        <button type="button" className="btn" onClick={() => onboarding.replay()}>
          Revoir
        </button>
      </Row>
      <Row title="Journal" help="Ce que le moteur a fait depuis son dernier lancement. Utile si quelque chose ne marche pas.">
        <button type="button" className="btn" onClick={() => void revealLog()}>
          <IconFolder />
          Ouvrir
        </button>
      </Row>
      <p className="note">Le moteur garde tes dernières minutes de jeu. L’application le lance toute seule à l’ouverture ; « Quitter Kairos » l’arrête (onglet Windows, ou l’icône près de l’horloge).</p>
    </>
  );
}

function WindowsTab() {
  const [d, change] = useDesktop();
  return (
    <>
      <h2>Windows</h2>
      <Row
        title="Lancer Kairos au démarrage de Windows"
        help={d && !d.can_open_at_login ? "Disponible dans la version installée de Kairos." : "Kairos démarre discrètement près de l’horloge : tes parties sont gardées sans que tu y penses."}
      >
        <Switch on={!!d?.open_at_login} label="Lancer au démarrage de Windows" disabled={!d?.can_open_at_login} onChange={(on) => void change({ open_at_login: on })} />
      </Row>
      <Row title="Garder Kairos près de l’horloge" help="Fermer la fenêtre ne quitte pas Kairos : il continue d’enregistrer, l’icône près de l’horloge rouvre la fenêtre.">
        <Switch on={d?.close_to_tray ?? true} label="Réduire dans la zone de notification" disabled={!d} onChange={(on) => void change({ close_to_tray: on })} />
      </Row>
      <Row title="Quitter Kairos" help="Arrête l’enregistrement et ferme Kairos complètement.">
        <button type="button" className="btn danger" onClick={() => void desktop.quit()}>
          Quitter
        </button>
      </Row>
    </>
  );
}
