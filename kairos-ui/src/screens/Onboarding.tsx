// Présentation du premier lancement : ce que fait Kairos, le raccourci (à essayer pour de vrai),
// la qualité, le son, le dossier des clips et la place de Kairos dans Windows. Chaque choix est enregistré tout de suite par le
// moteur ; s'il faut le redémarrer pour les appliquer, c'est fait à la fin.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { IconCheck, IconFolder, Logo } from "../components/Icons";
import { files, type EngineConfig } from "../lib/engine";
import { useDesktop } from "../lib/desktop";
import { onboarding } from "../lib/onboarding";
import { useStore } from "../lib/store";
import { fitMemory, useHotkeyCapture } from "./Settings";

const STEPS = ["welcome", "hotkey", "quality", "audio", "folder", "windows", "ready"] as const;
type Step = (typeof STEPS)[number];

const PRESETS: { id: string; label: string; detail: string; height: number; fps: number; hint?: string }[] = [
  { id: "perf", label: "Fluide", detail: "720p · 60 i/s", height: 720, fps: 60, hint: "Pour les PC modestes" },
  { id: "balanced", label: "Équilibré", detail: "1080p · 60 i/s", height: 1080, fps: 60, hint: "Recommandé" },
  { id: "quality", label: "Haute qualité", detail: "1440p · 60 i/s", height: 1440, fps: 60, hint: "Grosse carte graphique" },
];
const MEMORY: [number, string][] = [
  [60, "1 min"],
  [120, "2 min"],
  [300, "5 min"],
];
const AUDIO_HELP: Record<string, string> = {
  game: "Le son du jeu auquel tu joues, reconnu tout seul.",
  voice: "Tes potes en vocal, sur une piste à part.",
  browser: "Musique ou vidéo en fond, sur une piste à part.",
  other: "Sur une piste à part.",
};

export function Onboarding() {
  const { settings, connected, engineState, controlEngine } = useStore();
  const [index, setIndex] = useState(0);
  const [direction, setDirection] = useState<1 | -1>(1);
  const [finishing, setFinishing] = useState(false);
  const step: Step = STEPS[index];
  const config = settings?.config;

  const go = (delta: 1 | -1) => {
    setDirection(delta);
    setIndex((i) => Math.min(STEPS.length - 1, Math.max(0, i + delta)));
  };

  const finish = async () => {
    setFinishing(true);
    // Qualité, son ou dossier changés : le moteur redémarre pour les appliquer.
    if (settings?.restart_required) await controlEngine("restart");
    onboarding.finish();
  };

  const needsEngine = step !== "welcome" && step !== "windows" && step !== "ready";
  const waiting = needsEngine && !config;

  return (
    <main className="onboarding">
      <div className="ob-card glass" role="dialog" aria-modal="true" aria-label="Bienvenue sur Kairos">
        <div className="ob-progress" aria-label={`Étape ${index + 1} sur ${STEPS.length}`}>
          {STEPS.map((s, i) => (
            <span key={s} className={i < index ? "done" : i === index ? "current" : undefined} />
          ))}
        </div>

        <div key={step} className={`ob-step ${direction > 0 ? "from-right" : "from-left"}`}>
          {waiting ? (
            <Waiting phase={connected ? "loading" : (engineState?.phase ?? "idle")} />
          ) : step === "welcome" ? (
            <Welcome />
          ) : step === "hotkey" && config ? (
            <Hotkey />
          ) : step === "quality" && config ? (
            <Quality config={config} />
          ) : step === "audio" && config ? (
            <Audio config={config} />
          ) : step === "folder" && config ? (
            <Folder config={config} />
          ) : step === "windows" ? (
            <Windows />
          ) : (
            <Ready />
          )}
        </div>

        <div className="ob-actions">
          {index > 0 && !finishing ? (
            <button type="button" className="btn" onClick={() => go(-1)}>
              Retour
            </button>
          ) : (
            <span />
          )}
          {step === "welcome" ? (
            <button type="button" className="btn primary ob-next" onClick={() => go(1)}>
              C’est parti
            </button>
          ) : step === "ready" ? (
            <button type="button" className="btn primary ob-next" disabled={finishing} onClick={() => void finish()}>
              {finishing ? "Kairos applique tes réglages…" : "Ouvrir Kairos"}
            </button>
          ) : (
            <button type="button" className="btn primary ob-next" disabled={waiting} onClick={() => go(1)}>
              Continuer
            </button>
          )}
        </div>
      </div>
    </main>
  );
}

function Head({ kicker, title, children }: { kicker: string; title: string; children: ReactNode }) {
  return (
    <>
      <span className="ob-kicker">{kicker}</span>
      <h1 className="ob-title">{title}</h1>
      <p className="ob-text">{children}</p>
    </>
  );
}

function Waiting({ phase }: { phase: string }) {
  const text = phase === "missing" ? "Le moteur Kairos est introuvable : réinstalle l’application." : phase === "crashed" ? "Le moteur Kairos s’est arrêté. Relance l’application." : "Le moteur Kairos démarre…";
  return (
    <div className="ob-waiting">
      <span className="spinner" aria-hidden="true" />
      <p className="ob-text">{text}</p>
    </div>
  );
}

function Welcome() {
  return (
    <div className="ob-welcome">
      <span className="ob-logo">
        <Logo size={72} />
      </span>
      <Head kicker="Bienvenue" title="Ne rate plus jamais un moment">
        Kairos garde en continu tes dernières minutes de jeu, en mémoire, sans ralentir ta partie. Une action
        de folie ? Un raccourci, et elle est gardée.
      </Head>
      <ul className="ob-points">
        <li>
          <IconCheck /> Tous les jeux reconnus tout seuls
        </li>
        <li>
          <IconCheck /> Encodé par ta carte graphique, quelle qu’elle soit
        </li>
        <li>
          <IconCheck /> Jeu, vocal et micro sur des pistes séparées
        </li>
      </ul>
    </div>
  );
}

function Hotkey() {
  const { hotkey, updateConfig, clips, status } = useStore();
  const [listening, setListening] = useHotkeyCapture(updateConfig);
  const firstId = useRef(clips[0]?.id ?? null);
  const latest = clips[0];
  const tried = !!latest && latest.id !== firstId.current && latest.trigger === "hotkey";
  const ready = !!status?.recording && status.buffer_available_ms > 1500;

  return (
    <>
      <Head kicker="Étape 1 · Le raccourci" title="Un raccourci pour tout garder">
        En plein jeu, appuie dessus : Kairos garde les dernières secondes. Il marche partout, même
        fenêtre fermée.
      </Head>
      <div className={`ob-keys${tried ? " tried" : ""}`}>
        {listening ? (
          <span className="key big listening">…</span>
        ) : hotkey.length ? (
          hotkey.map((k) => (
            <span key={k} className="key big">
              {k}
            </span>
          ))
        ) : (
          <span className="chip muted">Désactivé</span>
        )}
      </div>
      <div className={`ob-try${tried ? " ok" : ""}`} role="status">
        {tried ? (
          <>
            <IconCheck /> Parfait, ton premier clip est dans « Mes clips ».
          </>
        ) : listening ? (
          "Appuie sur la combinaison voulue (Échap pour annuler)."
        ) : ready ? (
          "Essaie-le maintenant."
        ) : (
          "La mémoire se remplit, essaie dans quelques secondes."
        )}
      </div>
      <button type="button" className="btn ob-inline" onClick={() => setListening((l) => !l)}>
        {listening ? "Annuler" : "Choisir un autre raccourci"}
      </button>
    </>
  );
}

function Quality({ config: c }: { config: EngineConfig }) {
  const { updateConfig } = useStore();
  const current = PRESETS.find((p) => p.height === c.video.max_height && p.fps === c.video.fps)?.id;
  const pick = (height: number, fps: number) =>
    void updateConfig((n) => {
      n.video.max_height = height;
      n.video.fps = fps;
      n.video.bitrate_kbps = 0;
      fitMemory(n);
    });
  const memory = (seconds: number) =>
    void updateConfig((n) => {
      n.buffer.seconds = seconds;
      fitMemory(n);
    });
  return (
    <>
      <Head kicker="Étape 2 · L’image" title="Quelle qualité ?">
        Kairos s’adapte à ton écran et n’enregistre jamais plus grand que lui. Tu pourras changer ça dans les
        Réglages.
      </Head>
      <div className="ob-options" role="radiogroup" aria-label="Qualité">
        {PRESETS.map((p) => (
          <button key={p.id} type="button" role="radio" aria-checked={current === p.id} className="ob-option" onClick={() => pick(p.height, p.fps)}>
            <strong>{p.label}</strong>
            <span>{p.detail}</span>
            {p.hint && <em>{p.hint}</em>}
          </button>
        ))}
      </div>
      <div className="ob-row">
        <span>
          <strong>Gardé en mémoire</strong>
          <span>Ce que tu peux encore clipper après coup.</span>
        </span>
        <div role="group" aria-label="Durée gardée en mémoire" className="seg flat">
          {MEMORY.map(([s, label]) => (
            <button key={s} type="button" aria-pressed={c.buffer.seconds === s} onClick={() => memory(s)}>
              {label}
            </button>
          ))}
        </div>
      </div>
    </>
  );
}

function Audio({ config: c }: { config: EngineConfig }) {
  const { updateConfig } = useStore();
  return (
    <>
      <Head kicker="Étape 3 · Le son" title="Chaque son sur sa piste">
        Au montage, tu coupes ce que tu veux sans toucher au reste.
      </Head>
      <div className="ob-list">
        {c.audio.apps.map((app, i) => (
          <div key={app.name} className="ob-row">
            <span>
              <strong>{app.kind === "game" ? "Son du jeu" : app.name}</strong>
              <span>{AUDIO_HELP[app.kind] ?? AUDIO_HELP.other}</span>
            </span>
            <button
              type="button"
              role="switch"
              className="switch"
              aria-checked={app.enabled}
              aria-label={app.name}
              onClick={() => void updateConfig((n) => void (n.audio.apps[i].enabled = !app.enabled))}
            />
          </div>
        ))}
        <div className="ob-row">
          <span>
            <strong>Ton micro</strong>
            <span>Ta voix, sur sa propre piste.</span>
          </span>
          <button type="button" role="switch" className="switch" aria-checked={c.audio.microphone} aria-label="Micro" onClick={() => void updateConfig((n) => void (n.audio.microphone = !c.audio.microphone))} />
        </div>
      </div>
    </>
  );
}

function Folder({ config: c }: { config: EngineConfig }) {
  const { updateConfig } = useStore();
  const pick = async () => {
    const dir = await files.pickFolder(c.clips.directory).catch(() => null);
    if (dir && dir !== c.clips.directory) await updateConfig((n) => void (n.clips.directory = dir));
  };
  return (
    <>
      <Head kicker="Étape 4 · Le rangement" title="Où ranger tes clips ?">
        Un dossier par jeu, puis par jour. Seuls les moments que tu gardes sont écrits sur le disque.
      </Head>
      <div className="ob-folder">
        <IconFolder />
        <span className="ob-path">{c.clips.directory}</span>
        <button type="button" className="btn" onClick={() => void pick()}>
          Changer
        </button>
      </div>
    </>
  );
}

function Windows() {
  const [d, change] = useDesktop();
  return (
    <>
      <Head kicker="Étape 5 · Windows" title="Toujours prêt, sans y penser">
        Kairos peut se lancer avec Windows et rester près de l’horloge : tes parties sont gardées même si
        tu oublies de l’ouvrir.
      </Head>
      <div className="ob-list">
        <div className="ob-row">
          <span>
            <strong>Lancer Kairos au démarrage de Windows</strong>
            <span>{d && !d.can_open_at_login ? "Disponible dans la version installée." : "Discret : seule son icône apparaît près de l’horloge."}</span>
          </span>
          <button
            type="button"
            role="switch"
            className="switch"
            aria-checked={!!d?.open_at_login}
            aria-label="Lancer au démarrage de Windows"
            disabled={!d?.can_open_at_login}
            onClick={() => void change({ open_at_login: !d?.open_at_login })}
          />
        </div>
        <div className="ob-row">
          <span>
            <strong>Garder Kairos près de l’horloge</strong>
            <span>Fermer la fenêtre ne l’arrête pas : il continue d’enregistrer.</span>
          </span>
          <button
            type="button"
            role="switch"
            className="switch"
            aria-checked={d?.close_to_tray ?? true}
            aria-label="Réduire dans la zone de notification"
            disabled={!d}
            onClick={() => void change({ close_to_tray: !d?.close_to_tray })}
          />
        </div>
      </div>
    </>
  );
}

function Ready() {
  const { hotkey } = useStore();
  const [shown, setShown] = useState(false);
  useEffect(() => {
    const t = window.setTimeout(() => setShown(true), 60);
    return () => window.clearTimeout(t);
  }, []);
  return (
    <div className="ob-welcome">
      <span className={`ob-check${shown ? " in" : ""}`} aria-hidden="true">
        <svg viewBox="0 0 52 52" width="72" height="72">
          <circle cx="26" cy="26" r="24" pathLength={1} />
          <path d="M15 27l7 7 15-16" pathLength={1} />
        </svg>
      </span>
      <Head kicker="C’est prêt" title="Lance un jeu, Kairos s’occupe du reste">
        Kairos reconnaît ton jeu tout seul et range tes clips à son nom.
        {hotkey.length ? ` Pense à ${hotkey.join(" + ")} quand ça vaut le coup.` : ""}
      </Head>
    </div>
  );
}
