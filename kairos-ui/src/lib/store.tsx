// État partagé de l'interface : connexion au moteur, statut, clips et sessions.
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { connection, engine, EngineError, supervisor, type Clip, type EngineConfig, type EngineGame, type EngineState, type Session, type Settings, type Status } from "./engine";
import { onCatalogChange, setCatalog } from "./games";

export type Tone = "ok" | "error" | "info";
export interface Toast {
  id: number;
  text: string;
  tone: Tone;
}

interface Store {
  connected: boolean;
  status: Status | null;
  clips: Clip[];
  sessions: Session[];
  /** Jeux reconnus par le moteur, du plus récent au plus ancien. */
  games: EngineGame[];
  loaded: boolean;
  saving: boolean;
  toasts: Toast[];
  /** Réglages du moteur (kairos.toml), null tant qu'ils ne sont pas lus. */
  settings: Settings | null;
  /** Raccourci de sauvegarde en touches, ex. ["Alt", "F8"] ; vide s'il est désactivé. */
  hotkey: string[];
  /** Moteur vu par l'application : en marche, en cours de démarrage, planté… */
  engineState: EngineState | null;
  /** Lance, arrête ou relance le moteur ; `false` si ça n'a pas marché (toast affiché). */
  controlEngine: (action: "start" | "stop" | "restart") => Promise<boolean>;
  /** Modifie les réglages ; le moteur valide, enregistre et applique ce qui peut l'être. */
  updateConfig: (change: (c: EngineConfig) => void) => Promise<boolean>;
  notify: (text: string, tone?: Tone) => void;
  refresh: () => Promise<void>;
  saveClip: () => Promise<void>;
  renameClip: (clip: Clip, title: string) => Promise<Clip | null>;
  deleteClip: (clip: Clip) => Promise<boolean>;
}

const Ctx = createContext<Store | null>(null);

export function useStore(): Store {
  const store = useContext(Ctx);
  if (!store) throw new Error("useStore hors de <StoreProvider>");
  return store;
}

/** Message lisible pour une erreur du moteur. */
export function explain(e: unknown): string {
  if (e instanceof EngineError) {
    switch (e.code) {
      case "engine_offline":
        return "Le moteur Kairos ne tourne pas.";
      case "buffer_empty":
      case "not_recording":
        return "Rien à clipper : l’enregistrement n’a pas encore démarré.";
      case "clip_not_found":
        return "Ce clip n’existe plus.";
      case "timeout":
        return "Le moteur ne répond pas.";
      case "engine_missing":
        return "Le moteur Kairos est introuvable : réinstalle l’application.";
      case "engine_crashed":
        return "Le moteur Kairos s’est arrêté au démarrage.";
      default:
        return e.message || "Erreur du moteur.";
    }
  }
  return String(e);
}

const STATUS_EVERY = 1000;

export function StoreProvider({ children }: { children: ReactNode }) {
  const [connected, setConnected] = useState(false);
  const [status, setStatus] = useState<Status | null>(null);
  const [clips, setClips] = useState<Clip[]>([]);
  const [sessions, setSessions] = useState<Session[]>([]);
  const [games, setGames] = useState<EngineGame[]>([]);
  // Change quand une couleur d'icône est prête : les écrans se redessinent avec.
  const [palette, setPalette] = useState(0);
  const [loaded, setLoaded] = useState(false);
  const [saving, setSaving] = useState(false);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [engineState, setEngineState] = useState<EngineState | null>(null);
  const toastId = useRef(0);

  const notify = useCallback((text: string, tone: Tone = "info") => {
    const id = ++toastId.current;
    setToasts((t) => [...t.slice(-2), { id, text, tone }]);
    window.setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), 3600);
  }, []);

  const loadGames = useCallback(async () => {
    try {
      const list = await engine.games();
      setCatalog(list);
      setGames(list);
    } catch {
      // Moteur plus ancien ou arrêté : noms tirés des identifiants.
    }
  }, []);

  useEffect(() => onCatalogChange(() => setPalette((n) => n + 1)), []);

  const refresh = useCallback(async () => {
    try {
      const [c, s] = await Promise.all([engine.clips(), engine.sessions()]);
      await loadGames();
      setClips(c);
      setSessions(s);
      setLoaded(true);
      setSettings(await engine.settings());
    } catch {
      // Moteur arrêté : on garde la dernière liste connue.
    }
  }, [loadGames]);

  // Nouveau jeu reconnu (nouvelle session) : son nom et son icône, et la session dans la liste.
  const sessionId = status?.session?.id;
  const sessionGame = status?.session?.game ?? null;
  useEffect(() => {
    if (sessionId === undefined) return;
    if (sessionGame && !games.some((g) => g.id === sessionGame)) void loadGames();
    void engine.sessions().then(setSessions, () => {});
  }, [sessionId, sessionGame]); // eslint-disable-line react-hooks/exhaustive-deps

  // Connexion : état initial puis changements poussés par le pont.
  useEffect(() => {
    let alive = true;
    connection.current().then((c) => alive && setConnected(c), () => {});
    const off = connection.onChange((c) => setConnected(c));
    return () => {
      alive = false;
      off.then((f) => f());
    };
  }, []);

  // Moteur lancé et surveillé par l'application.
  useEffect(() => {
    let alive = true;
    supervisor.state().then((s) => alive && setEngineState(s), () => {});
    const off = supervisor.onChange(setEngineState);
    return () => {
      alive = false;
      off.then((f) => f());
    };
  }, []);

  // À chaque (re)connexion : listes complètes.
  useEffect(() => {
    if (connected) void refresh();
    else setStatus(null);
  }, [connected, refresh]);

  // Statut : léger, interrogé chaque seconde tant que le moteur répond.
  useEffect(() => {
    if (!connected) return;
    let alive = true;
    const tick = async () => {
      try {
        const s = await engine.status();
        if (alive) setStatus(s);
      } catch {
        /* la connexion signalera la coupure */
      }
    };
    void tick();
    const timer = window.setInterval(tick, STATUS_EVERY);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [connected]);

  // Nouveau clip (raccourci, auto-clip, bouton) : en tête de liste sans tout recharger.
  useEffect(() => {
    const off = connection.onPush((event, data) => {
      if (event !== "clip_saved") return;
      const clip = data as Clip;
      setClips((list) => [clip, ...list.filter((c) => c.id !== clip.id)]);
      void engine.sessions().then(setSessions, () => {});
    });
    return () => {
      off.then((f) => f());
    };
  }, []);

  const saveClip = useCallback(async () => {
    if (saving) return;
    setSaving(true);
    try {
      const clip = await engine.saveClip();
      setClips((list) => [clip, ...list.filter((c) => c.id !== clip.id)]);
      notify("Clip gardé", "ok");
    } catch (e) {
      notify(explain(e), "error");
    } finally {
      setSaving(false);
    }
  }, [saving, notify]);

  const renameClip = useCallback(
    async (clip: Clip, title: string) => {
      try {
        const updated = await engine.rename(clip.id, title);
        setClips((list) => list.map((c) => (c.id === updated.id ? updated : c)));
        return updated;
      } catch (e) {
        notify(explain(e), "error");
        return null;
      }
    },
    [notify],
  );

  const deleteClip = useCallback(
    async (clip: Clip) => {
      try {
        await engine.remove(clip.id);
        setClips((list) => list.filter((c) => c.id !== clip.id));
        notify("Clip supprimé", "ok");
        return true;
      } catch (e) {
        notify(explain(e), "error");
        return false;
      }
    },
    [notify],
  );

  const updateConfig = useCallback(
    async (change: (c: EngineConfig) => void) => {
      if (!settings) return false;
      const next = structuredClone(settings.config);
      change(next);
      try {
        setSettings(await engine.saveSettings(next));
        return true;
      } catch (e) {
        notify(explain(e), "error");
        return false;
      }
    },
    [settings, notify],
  );

  const controlEngine = useCallback(
    async (action: "start" | "stop" | "restart") => {
      try {
        setEngineState(await supervisor[action]());
        if (action === "restart") notify("Moteur redémarré, réglages appliqués", "ok");
        if (action === "stop") notify("Moteur arrêté : plus d’enregistrement", "info");
        return true;
      } catch (e) {
        notify(explain(e), "error");
        return false;
      }
    },
    [notify],
  );

  const hotkey = useMemo(() => {
    const value = settings?.config.hotkeys.save_clip.trim() ?? "Alt+F8";
    return value ? value.split("+") : [];
  }, [settings]);

  const value = useMemo<Store>(
    () => ({ connected, status, clips, sessions, games, loaded, saving, toasts, settings, hotkey, engineState, controlEngine, updateConfig, notify, refresh, saveClip, renameClip, deleteClip }),
    // `palette` : redessine quand une couleur d'icône arrive.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [palette, connected, status, clips, sessions, games, loaded, saving, toasts, settings, hotkey, engineState, controlEngine, updateConfig, notify, refresh, saveClip, renameClip, deleteClip],
  );
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}
