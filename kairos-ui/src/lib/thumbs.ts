// Miniatures des clips, extraites de la vidéo elle-même (le moteur n'en produit pas).
// Une image JPEG réduite par clip, gardée en mémoire ; au plus 2 extractions à la fois pour
// ne pas décoder 40 vidéos d'un coup. Si le navigateur refuse la copie de l'image, on se
// rabat sur un <video> figé sur la même image.
import { useEffect, useState } from "react";
import { files, type Clip } from "./engine";

/** URL de l'image, `"video"` (repli) ou absent (pas encore prête). */
export type Thumb = string;

const cache = new Map<string, Thumb>();
const listeners = new Map<string, Set<(t: Thumb) => void>>();
const queue: Clip[] = [];
const queued = new Set<string>();
let running = 0;
const PARALLEL = 2;
const WIDTH = 640;

function publish(path: string, thumb: Thumb) {
  cache.set(path, thumb);
  listeners.get(path)?.forEach((f) => f(thumb));
}

function grab(clip: Clip): Promise<Thumb> {
  return new Promise((resolve) => {
    const video = document.createElement("video");
    let done = false;
    const finish = (t: Thumb) => {
      if (done) return;
      done = true;
      video.removeAttribute("src");
      video.load();
      resolve(t);
    };
    video.crossOrigin = "anonymous";
    video.muted = true;
    video.preload = "auto";
    let tries = 0;
    let at = 0;
    video.onloadedmetadata = () => {
      const d = Number.isFinite(video.duration) ? video.duration : 0;
      at = Math.min(1.5, d * 0.3);
      video.currentTime = at;
    };
    const draw = () => {
      try {
        const h = Math.round((WIDTH * video.videoHeight) / Math.max(1, video.videoWidth));
        const canvas = document.createElement("canvas");
        canvas.width = WIDTH;
        canvas.height = h || 360;
        const ctx = canvas.getContext("2d", { willReadFrequently: true });
        if (!ctx) return finish("video");
        ctx.drawImage(video, 0, 0, canvas.width, canvas.height);
        // Image pas encore décodée (toute noire) : on retente un peu plus loin.
        if (isBlank(ctx, canvas.width, canvas.height) && tries++ < 3) {
          at += 0.7;
          video.currentTime = Math.min(at, Math.max(0, video.duration - 0.1));
          return;
        }
        finish(canvas.toDataURL("image/jpeg", 0.82));
      } catch {
        finish("video");
      }
    };
    // Attend que l'image cherchée soit vraiment présentée, pas seulement trouvée.
    // (rVFC peut ne jamais venir pour une vidéo hors du DOM : délai de secours.)
    let seek = 0;
    video.onseeked = () => {
      const mine = ++seek;
      const once = () => mine === seek && (seek++, draw());
      const v = video as HTMLVideoElement & { requestVideoFrameCallback?: (cb: () => void) => number };
      v.requestVideoFrameCallback?.(once);
      window.setTimeout(once, 150);
    };
    video.onerror = () => finish("video");
    window.setTimeout(() => finish("video"), 8000);
    video.src = files.src(clip);
  });
}

function isBlank(ctx: CanvasRenderingContext2D, w: number, h: number): boolean {
  const { data } = ctx.getImageData(0, 0, w, h);
  const step = Math.max(4, Math.floor(data.length / 4 / 400)) * 4;
  for (let i = 0; i < data.length; i += step) {
    if (data[i] + data[i + 1] + data[i + 2] > 24) return false;
  }
  return true;
}

function pump() {
  while (running < PARALLEL && queue.length) {
    const clip = queue.shift()!;
    running++;
    void grab(clip).then((t) => {
      running--;
      queued.delete(clip.path);
      publish(clip.path, t);
      pump();
    });
  }
}

function request(clip: Clip, urgent: boolean) {
  if (cache.has(clip.path) || queued.has(clip.path)) return;
  queued.add(clip.path);
  if (urgent) queue.unshift(clip);
  else queue.push(clip);
  pump();
}

/** Miniature d'un clip ; `wanted` faux tant qu'elle n'est pas à l'écran. */
export function useThumb(clip: Clip | null | undefined, wanted = true, urgent = false): Thumb | undefined {
  const path = clip?.path;
  const [thumb, setThumb] = useState<Thumb | undefined>(path ? cache.get(path) : undefined);

  useEffect(() => {
    if (!path) {
      setThumb(undefined);
      return;
    }
    setThumb(cache.get(path));
    let set = listeners.get(path);
    if (!set) listeners.set(path, (set = new Set()));
    set.add(setThumb);
    return () => {
      set!.delete(setThumb);
    };
  }, [path]);

  useEffect(() => {
    if (clip && wanted) request(clip, urgent);
  }, [clip, wanted, urgent]);

  return thumb;
}
