// Actions sur le fichier d'un clip, avec leur message de retour.
import { files, type Clip } from "./engine";
import { explain, type Tone } from "./store";

type Notify = (text: string, tone?: Tone) => void;

export async function copyClip(clip: Clip, notify: Notify) {
  try {
    await files.copy(clip);
    notify("Vidéo copiée : colle-la dans Discord avec Ctrl+V", "ok");
  } catch (e) {
    notify(explainFile(e), "error");
  }
}

export async function exportClip(clip: Clip, notify: Notify) {
  try {
    const dest = await files.export(clip);
    if (dest) notify("Clip exporté", "ok");
  } catch (e) {
    notify(explainFile(e), "error");
  }
}

export async function revealClip(clip: Clip, notify: Notify) {
  try {
    await files.reveal(clip);
  } catch (e) {
    notify(explainFile(e), "error");
  }
}

function explainFile(e: unknown): string {
  const err = e as { code?: string; message?: string };
  if (err?.code === "clip_not_found") return "Le fichier de ce clip n’existe plus.";
  return err?.message ?? explain(e);
}

/** Plus longue série de kills du clip : « ×3 », « ×4 », « ACE ». */
export function streakBadge(maxStreak: number): string {
  if (maxStreak >= 5) return "ACE";
  return maxStreak >= 2 ? `×${maxStreak}` : "";
}
