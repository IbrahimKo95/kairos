// Mise en forme française des durées, dates et tailles.
import type { CSSProperties } from "react";

/** 31 400 ms → « 0:31 », 3 725 000 → « 1:02:05 ». */
export function clock(ms: number): string {
  const total = Math.max(0, Math.round(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = String(total % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
}

/** Durée de session : « 52 min », « 1 h 12 ». */
export function span(ms: number): string {
  const min = Math.max(1, Math.round(ms / 60000));
  if (min < 60) return `${min} min`;
  const h = Math.floor(min / 60);
  const rest = min % 60;
  return rest ? `${h} h ${String(rest).padStart(2, "0")}` : `${h} h`;
}

export function size(bytes: number): string {
  if (bytes >= 1e9) return `${(bytes / 1e9).toLocaleString("fr-FR", { maximumFractionDigits: 1 })} Go`;
  if (bytes >= 1e6) return `${Math.round(bytes / 1e6)} Mo`;
  return `${Math.max(1, Math.round(bytes / 1e3))} ko`;
}

const time = new Intl.DateTimeFormat("fr-FR", { hour: "2-digit", minute: "2-digit" });
const weekday = new Intl.DateTimeFormat("fr-FR", { weekday: "long" });
const date = new Intl.DateTimeFormat("fr-FR", { day: "numeric", month: "long" });

export const hour = (ms: number) => time.format(ms);

function startOfDay(ms: number): number {
  const d = new Date(ms);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

/** « Aujourd'hui », « Hier », « Samedi », puis « 12 novembre ». */
export function day(ms: number, now = Date.now()): string {
  const days = Math.round((startOfDay(now) - startOfDay(ms)) / 86_400_000);
  if (days <= 0) return "Aujourd’hui";
  if (days === 1) return "Hier";
  if (days < 7) {
    const w = weekday.format(ms);
    return w.charAt(0).toUpperCase() + w.slice(1);
  }
  return date.format(ms);
}

/** « il y a 5 min », « il y a 2 h », « hier », « samedi », « 12 novembre ». */
export function ago(ms: number, now = Date.now()): string {
  const min = Math.floor((now - ms) / 60000);
  if (min < 1) return "à l’instant";
  if (min < 60) return `il y a ${min} min`;
  if (min < 6 * 60) return `il y a ${Math.floor(min / 60)} h`;
  return day(ms, now).toLowerCase().replace("aujourd’hui", `aujourd’hui ${hour(ms)}`);
}

export function plural(n: number, one: string, many = `${one}s`): string {
  return `${n.toLocaleString("fr-FR")} ${n > 1 ? many : one}`;
}

/** Rang d'un élément dans une liste qui arrive en cascade (classe `rise`). */
export function rise(index: number): CSSProperties {
  return { "--i": index } as CSSProperties;
}
