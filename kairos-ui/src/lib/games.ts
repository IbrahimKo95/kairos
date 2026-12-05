// Jeux affichés : ceux que le moteur a reconnus sur ce PC (`games.list`), avec leur nom et leur
// icône lus dans le jeu lui-même. Aucune liste écrite à la main : la couleur d'un jeu est tirée
// de son icône (ou de son identifiant s'il n'en a pas).
import type { EngineGame } from "./engine";

export interface GameInfo {
  id: string;
  name: string;
  /** Icône PNG (URL `data:`), null si le moteur n'a pas pu la lire. */
  icon: string | null;
  color: string;
}

const OFF_GAME: GameInfo = { id: "", name: "Hors jeu", icon: null, color: "#B4B4BE" };

const catalog = new Map<string, GameInfo>();
const colors = new Map<string, string>();
const listeners = new Set<() => void>();

/** Couleur stable d'un identifiant, en attendant (ou à défaut) celle de l'icône. */
function hashColor(id: string): string {
  let h = 0;
  for (const c of id) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return `hsl(${h % 360} 70% 64%)`;
}

const SMALL_WORDS = new Set(["of", "the", "and", "de", "du", "des", "la", "le", "les", "et"]);

/** Nom lisible d'un identifiant absent du catalogue (`league_of_legends` → « League of Legends »,
 *  `cs2` → « CS2 »). Le vrai nom arrive dès que le moteur a vu le jeu. */
function prettify(id: string): string {
  const words = id.split(/_+/).filter(Boolean);
  if (words.length === 1 && words[0].length <= 4) return words[0].toUpperCase();
  return words.map((w, i) => (i > 0 && SMALL_WORDS.has(w) ? w : w.charAt(0).toUpperCase() + w.slice(1))).join(" ");
}

export function game(id: string | null | undefined): GameInfo {
  if (!id) return OFF_GAME;
  return catalog.get(id) ?? { id, name: prettify(id), icon: null, color: colors.get(id) ?? hashColor(id) };
}

/** Remplace le catalogue par la liste du moteur, puis calcule la couleur de chaque icône. */
export function setCatalog(list: EngineGame[]): void {
  catalog.clear();
  for (const g of list) {
    catalog.set(g.id, { id: g.id, name: g.name, icon: g.icon, color: colors.get(g.id) ?? hashColor(g.id) });
    if (g.icon && !colors.has(g.id)) {
      void iconColor(g.icon).then((color) => {
        if (!color) return;
        colors.set(g.id, color);
        const known = catalog.get(g.id);
        if (known) catalog.set(g.id, { ...known, color });
        listeners.forEach((l) => l());
      });
    }
  }
}

/** Prévenu quand une couleur d'icône est prête (pour redessiner). */
export function onCatalogChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Couleur dominante et vive d'une icône, ramenée à une clarté lisible sur le fond sombre. */
async function iconColor(src: string): Promise<string | null> {
  const img = new Image();
  img.src = src;
  try {
    await img.decode();
  } catch {
    return null;
  }
  const size = 24;
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = size;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) return null;
  ctx.drawImage(img, 0, 0, size, size);
  const data = ctx.getImageData(0, 0, size, size).data;
  // Moyenne pondérée par la saturation : les pixels gris ou transparents comptent peu.
  let r = 0;
  let g = 0;
  let b = 0;
  let weight = 0;
  for (let i = 0; i < data.length; i += 4) {
    if (data[i + 3] < 128) continue;
    const max = Math.max(data[i], data[i + 1], data[i + 2]);
    const min = Math.min(data[i], data[i + 1], data[i + 2]);
    const w = 0.05 + (max - min) / 255;
    r += data[i] * w;
    g += data[i + 1] * w;
    b += data[i + 2] * w;
    weight += w;
  }
  if (!weight) return null;
  const [h, s] = hsl(r / weight, g / weight, b / weight);
  if (s < 0.12) return `hsl(${Math.round(h)} 8% 72%)`;
  return `hsl(${Math.round(h)} ${Math.round(Math.max(s, 0.55) * 100)}% 64%)`;
}

function hsl(r: number, g: number, b: number): [number, number] {
  r /= 255;
  g /= 255;
  b /= 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const d = max - min;
  if (!d) return [0, 0];
  const l = (max + min) / 2;
  const s = d / (1 - Math.abs(2 * l - 1));
  let h = max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  h *= 60;
  return [h < 0 ? h + 360 : h, s];
}

export const TRIGGER_LABEL: Record<string, string> = {
  hotkey: "Raccourci",
  auto: "Auto-clip",
  voice: "Commande vocale",
  remote: "Depuis l’app",
  match: "Partie complète",
};
