// Client du moteur kairosd : mêmes méthodes et mêmes formes que le protocole IPC v1
// (kairos-engine/crates/kairos-ipc/src/protocol.rs).
import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Trigger = "hotkey" | "voice" | "remote" | "auto" | "match";

export interface Clip {
  id: number;
  session_id: number;
  game: string | null;
  title: string;
  trigger: Trigger;
  path: string;
  duration_ms: number;
  size_bytes: number;
  created_at_unix_ms: number;
}

/** Jeu reconnu sur ce PC par le moteur (nom et icône lus dans le jeu). */
export interface EngineGame {
  id: string;
  name: string;
  /** PNG en URL `data:`. */
  icon: string | null;
  last_seen_unix_ms: number;
}

export interface Session {
  id: number;
  game: string | null;
  started_at_unix_ms: number;
  active: boolean;
  duration_ms: number | null;
}

export interface Status {
  session: Session | null;
  recording: boolean;
  resolution: string | null;
  fps: number | null;
  audio_tracks: string[];
  buffer_window_ms: number;
  buffer_available_ms: number;
  buffer_bytes: number;
  packets_in: number;
  packets_rejected: number;
  auto_clip_pending: boolean;
  /** La partie en cours est enregistrée en entier. */
  match_recording?: boolean;
}

export type EventKind = "kill" | "death" | "assist" | "objective" | "round_end" | "match_end" | "bookmark";

export interface GameEvent {
  kind: EventKind;
  offset_ms?: number;
  streak?: number;
  name?: string;
  won?: boolean;
  label?: string;
}

export interface Timeline {
  clip: Clip;
  events: GameEvent[];
  inputs: { offset_ms: number; key: string; down: boolean }[];
}

export interface AutoClip {
  enabled: boolean;
  min_streak: number;
  on_objectives: boolean;
  pre_roll_seconds: number;
  post_roll_seconds: number;
  max_length_seconds: number;
}

/** Contenu de kairos.toml (mêmes sections et mêmes noms). */
export interface EngineConfig {
  buffer: { seconds: number; max_memory_mb: number };
  clips: { directory: string; default_length_seconds: number };
  auto_clip: {
    enabled: boolean;
    min_streak: number;
    on_objectives: boolean;
    pre_roll_seconds: number;
    post_roll_seconds: number;
    max_length_seconds: number;
  };
  video: { fps: number; max_height: number; bitrate_kbps: number };
  audio: {
    enabled: boolean;
    microphone: boolean;
    bitrate_kbps: number;
    apps: { name: string; enabled: boolean; kind: "game" | "voice" | "browser" | "other"; processes: string[] }[];
  };
  hotkeys: { save_clip: string };
  /** Jeux dont chaque partie est enregistrée en entier (identifiants de `games.list`). */
  matches?: { record: string[] };
  ipc: { name: string };
}

export interface Settings {
  config: EngineConfig;
  path: string;
  /** Des changements attendent le prochain démarrage du moteur. */
  restart_required: boolean;
}

/** Erreur du moteur (`clip_not_found`…) ou du pont (`engine_offline`, `timeout`). */
export class EngineError extends Error {
  constructor(public code: string, message: string) {
    super(message);
  }
}

async function call<T>(method: string, params?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>("ipc_call", { method, params: params ?? null });
  } catch (e) {
    const err = e as { code?: string; message?: string };
    throw new EngineError(err?.code ?? "internal", err?.message ?? String(e));
  }
}

export const engine = {
  status: () => call<Status>("status"),
  clips: (filter: { game?: string; session?: number; limit?: number } = {}) =>
    call<Clip[]>("clips.list", { game: null, session: null, limit: 500, ...filter }),
  sessions: (limit = 50) => call<Session[]>("sessions.recent", { limit }),
  games: () => call<EngineGame[]>("games.list"),
  saveClip: (seconds?: number, title?: string) =>
    call<Clip>("clip.save", { seconds: seconds ?? null, title: title ?? null }),
  rename: (id: number, title: string) => call<Clip>("clip.rename", { id, title }),
  remove: (id: number) => call<null>("clip.delete", { id }),
  timeline: (id: number) => call<Timeline>("clip.timeline", { id }),
  autoClip: () => call<AutoClip>("autoclip.get"),
  settings: () => call<Settings>("config.get"),
  saveSettings: (config: EngineConfig) => call<Settings>("config.set", { config }),
  setAutoClip: (policy: AutoClip) => call<AutoClip>("autoclip.set", policy as unknown as Record<string, unknown>),
};

export const files = {
  /** URL lisible par <video> (protocole asset de Tauri, limité aux clips connus). */
  src: (clip: Clip) => convertFileSrc(clip.path),
  reveal: (clip: Clip) => invoke<void>("reveal_clip", { path: clip.path }),
  copy: (clip: Clip) => invoke<void>("copy_clip", { path: clip.path }),
  export: (clip: Clip) => invoke<string | null>("export_clip", { path: clip.path, title: clip.title }),
  pickFolder: (current?: string) => invoke<string | null>("pick_folder", { current: current ?? null }),
};

/** Moteur lancé et surveillé par l'application (src-tauri/src/engine.rs). */
export type EnginePhase = "idle" | "starting" | "running" | "stopping" | "stopped" | "missing" | "crashed";

export interface EngineState {
  phase: EnginePhase;
  /** Pourquoi il s'est arrêté (dernière ligne du journal), chemin cherché… */
  detail: string | null;
  /** Journal du dernier lancement. */
  log: string | null;
}

async function command<T>(name: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(name, args);
  } catch (e) {
    const err = e as { code?: string; message?: string };
    throw new EngineError(err?.code ?? "internal", err?.message ?? String(e));
  }
}

export const supervisor = {
  state: () => command<EngineState>("engine_state"),
  start: () => command<EngineState>("start_engine"),
  stop: () => command<EngineState>("stop_engine"),
  restart: () => command<EngineState>("restart_engine"),
  revealLog: () => command<void>("reveal_engine_log"),
  onChange: (cb: (state: EngineState) => void): Promise<UnlistenFn> =>
    listen<EngineState>("kairos://engine", (e) => cb(e.payload)),
};

/** Kairos dans Windows : zone de notification et lancement au démarrage. */
export interface DesktopSettings {
  close_to_tray: boolean;
  open_at_login: boolean;
  /** Faux en développement : seule la version installée s'inscrit au démarrage. */
  can_open_at_login: boolean;
}

export const desktop = {
  get: () => command<DesktopSettings>("desktop_settings"),
  set: (change: { close_to_tray?: boolean; open_at_login?: boolean }) => command<DesktopSettings>("set_desktop_settings", { change }),
  quit: () => command<void>("quit_app"),
};

export const connection = {
  current: () => invoke<boolean>("engine_connected"),
  onChange: (cb: (connected: boolean) => void): Promise<UnlistenFn> =>
    listen<boolean>("kairos://connection", (e) => cb(e.payload)),
  onPush: (cb: (event: string, data: unknown) => void): Promise<UnlistenFn> =>
    listen<{ event: string; data: unknown }>("kairos://push", (e) => cb(e.payload.event, e.payload.data)),
};
