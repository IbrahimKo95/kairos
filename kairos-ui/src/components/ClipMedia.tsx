// Image d'un clip : miniature, aperçu animé au survol, ou dégradé de la couleur du jeu en
// attendant.
import { useEffect, useRef, useState } from "react";
import { files, type Clip } from "../lib/engine";
import { game } from "../lib/games";
import { useThumb } from "../lib/thumbs";

/** Dégradé de repli, teinté par le jeu. */
export function Scene({ color = "#FF8A4C" }: { color?: string }) {
  return (
    <span
      className="scene"
      aria-hidden="true"
      style={{
        display: "block",
        background: `radial-gradient(120% 90% at 70% 20%, color-mix(in srgb, ${color} 33%, transparent) 0%, transparent 60%), radial-gradient(100% 80% at 10% 100%, #FF8A4C33 0%, transparent 55%), linear-gradient(160deg, #15121c 0%, #0a090e 100%)`,
      }}
    />
  );
}

/** Visuel d'un jeu sans clip : fond à sa couleur et son icône au centre. */
export function GameArt({ color, icon }: { color: string; icon: string | null }) {
  return (
    <>
      <Scene color={color} />
      {icon && <img className="game-icon-art" src={icon} alt="" draggable={false} />}
    </>
  );
}

function useVisible<T extends Element>(): [React.RefObject<T | null>, boolean] {
  const ref = useRef<T>(null);
  const [visible, setVisible] = useState(false);
  useEffect(() => {
    const el = ref.current;
    if (!el || visible) return;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setVisible(true);
          io.disconnect();
        }
      },
      { rootMargin: "300px" },
    );
    io.observe(el);
    return () => io.disconnect();
  }, [visible]);
  return [ref, visible];
}

interface Props {
  clip: Clip;
  /** Lit l'aperçu muet (survol de la carte). */
  preview?: boolean;
  urgent?: boolean;
}

export function ClipMedia({ clip, preview = false, urgent = false }: Props) {
  const [ref, visible] = useVisible<HTMLSpanElement>();
  const thumb = useThumb(clip, visible || urgent, urgent);
  const color = game(clip.game).color;

  return (
    <span ref={ref} style={{ position: "absolute", inset: 0, display: "block" }}>
      {!thumb && <Scene color={color} />}
      {thumb && thumb !== "video" && <img src={thumb} alt="" draggable={false} style={fill} />}
      {thumb === "video" && <video src={`${files.src(clip)}#t=1.5`} preload="metadata" muted style={fill} />}
      {preview && <video src={files.src(clip)} autoPlay muted loop playsInline style={{ ...fill, animation: "fade 200ms ease both" }} />}
    </span>
  );
}

const fill: React.CSSProperties = { position: "absolute", inset: 0, width: "100%", height: "100%", objectFit: "cover", display: "block" };
