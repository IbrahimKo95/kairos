// Animation de lancement : le K se trace, le point s'allume, le nom apparaît, puis l'app.
import { useEffect, useState } from "react";

/** Durée totale avant que l'app prenne la main (la sortie dure 380 ms de plus). */
const HOLD_MS = 1250;

export function Splash({ onDone }: { onDone: () => void }) {
  const [leaving, setLeaving] = useState(false);

  useEffect(() => {
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const hold = window.setTimeout(() => setLeaving(true), reduced ? 150 : HOLD_MS);
    return () => window.clearTimeout(hold);
  }, []);

  useEffect(() => {
    if (!leaving) return;
    const done = window.setTimeout(onDone, 380);
    return () => window.clearTimeout(done);
  }, [leaving, onDone]);

  return (
    <div className={`splash${leaving ? " leaving" : ""}`} aria-hidden="true" data-tauri-drag-region>
      <div className="splash-mark">
        <svg viewBox="0 0 100 100" width="96" height="96">
          <path className="splash-stem" d="M28 16V84" pathLength={1} />
          <path className="splash-arm" d="M55 40L75 18" pathLength={1} />
          <path className="splash-leg" d="M55 60L77 84" pathLength={1} />
          <circle className="splash-dot" cx="44" cy="50" r="11" />
        </svg>
        <span className="splash-glow" />
      </div>
      <span className="splash-word">Kairos</span>
    </div>
  );
}
