// « Mes clips » : le dernier clip en grand, puis tous les autres.
import { useEffect, useMemo, useRef, useState } from "react";
import { ClipMedia } from "../components/ClipMedia";
import { OfflineBanner } from "../components/Chrome";
import { IconClips, IconCopy, IconExport, IconPlay, IconSearch } from "../components/Icons";
import { copyClip, exportClip, streakBadge } from "../lib/actions";
import { engine, type Clip, type Timeline } from "../lib/engine";
import { ago, clock, plural, rise } from "../lib/format";
import { game, TRIGGER_LABEL } from "../lib/games";
import { useStore } from "../lib/store";

interface Props {
  featured: Clip | null;
  onFeature: (clip: Clip) => void;
  onOpen: (clip: Clip) => void;
}

const WEEK = 7 * 86_400_000;

export function ClipsScreen({ featured, onFeature, onOpen }: Props) {
  const { clips, loaded } = useStore();
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState("all");
  const scroller = useRef<HTMLDivElement>(null);

  const games = useMemo(() => {
    const ids = [...new Set(clips.map((c) => c.game ?? ""))];
    return ids.map((id) => game(id || null)).sort((a, b) => a.name.localeCompare(b.name));
  }, [clips]);

  const shown = useMemo(() => {
    const q = query.trim().toLocaleLowerCase("fr");
    return clips.filter((c) => {
      if (filter !== "all" && (c.game ?? "") !== filter) return false;
      if (!q) return true;
      return `${c.title} ${game(c.game).name}`.toLocaleLowerCase("fr").includes(q);
    });
  }, [clips, query, filter]);

  const hero = featured && shown.some((c) => c.id === featured.id) ? featured : shown[0] ?? null;
  const rest = shown.filter((c) => c.id !== hero?.id);
  const thisWeek = clips.filter((c) => Date.now() - c.created_at_unix_ms < WEEK).length;

  const feature = (clip: Clip) => {
    onFeature(clip);
    scroller.current?.scrollTo({ top: 0, behavior: "smooth" });
  };

  return (
    <main className="main screen-enter">
      <div className="head">
        <label className="search glass">
          <IconSearch />
          <input type="search" placeholder="Rechercher un clip" aria-label="Rechercher un clip" value={query} onChange={(e) => setQuery(e.target.value)} />
        </label>
        {games.length > 1 && (
          <div role="group" aria-label="Filtrer par jeu" className="seg glass end">
            <button type="button" aria-pressed={filter === "all"} onClick={() => setFilter("all")}>
              Tous
            </button>
            {games.map((g) => (
              <button key={g.id} type="button" aria-pressed={filter === g.id} onClick={() => setFilter(g.id)}>
                {g.name}
              </button>
            ))}
          </div>
        )}
      </div>

      <OfflineBanner />

      <div className="scroll" ref={scroller}>
        {hero ? (
          <Hero clip={hero} latest={hero.id === clips[0]?.id} onOpen={onOpen} />
        ) : (
          loaded && <Empty searching={!!query || filter !== "all"} />
        )}

        {rest.length > 0 && (
          <section aria-labelledby="t-recents" style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <div className="section-head">
              <h2 id="t-recents">{query || filter !== "all" ? "Résultats" : "Récents"}</h2>
              <span className="n">{query || filter !== "all" ? plural(shown.length, "clip") : `${plural(thisWeek, "clip")} cette semaine`}</span>
            </div>
            <div className="grid">
              {rest.map((c, i) => (
                <ClipCard key={c.id} index={i} clip={c} onPick={() => feature(c)} onOpen={() => onOpen(c)} />
              ))}
            </div>
          </section>
        )}
      </div>
    </main>
  );
}

function Hero({ clip, latest, onOpen }: { clip: Clip; latest: boolean; onOpen: (c: Clip) => void }) {
  const { notify } = useStore();
  const [timeline, setTimeline] = useState<Timeline | null>(null);
  const g = game(clip.game);

  useEffect(() => {
    let alive = true;
    setTimeline(null);
    engine.timeline(clip.id).then((t) => alive && setTimeline(t), () => {});
    return () => {
      alive = false;
    };
  }, [clip.id]);

  const kills = timeline?.events.filter((e) => e.kind === "kill") ?? [];
  const badge = streakBadge(Math.max(0, ...kills.map((k) => k.streak ?? 1)));

  return (
    <div className="hero">
      <ClipMedia clip={clip} urgent />
      <span className="hero-shade" />
      <span className="hero-tag chip glassy">{latest ? "Dernier clip" : "À revoir"}</span>
      <button type="button" className="play" aria-label={`Lire « ${clip.title} »`} onClick={() => onOpen(clip)}>
        <IconPlay color="#F5F5F7" />
      </button>
      <div className="hero-foot">
        <div className="hero-info">
          <div className="hero-chips">
            {badge && <span className="chip badge">{badge}</span>}
            {kills.length > 0 && <span className="chip glassy n">{plural(kills.length, "kill")}</span>}
            <span className="chip glassy">{TRIGGER_LABEL[clip.trigger] ?? clip.trigger}</span>
          </div>
          <button type="button" className="hero-title" onClick={() => onOpen(clip)}>
            {clip.title}
          </button>
          <span className="hero-meta n">
            {g.name} · {ago(clip.created_at_unix_ms)} · {clock(clip.duration_ms)}
          </span>
        </div>
        <div className="hero-actions">
          <button type="button" className="btn dark" onClick={() => void copyClip(clip, notify)}>
            <IconCopy />
            Copier la vidéo
          </button>
          <button type="button" className="btn light" onClick={() => void exportClip(clip, notify)}>
            <IconExport />
            Exporter
          </button>
        </div>
      </div>
    </div>
  );
}

function ClipCard({ clip, index, onPick, onOpen }: { clip: Clip; index: number; onPick: () => void; onOpen: () => void }) {
  const [hover, setHover] = useState(false);
  const g = game(clip.game);
  return (
    <button
      type="button"
      className="card rise"
      style={rise(index)}
      onClick={onPick}
      onDoubleClick={onOpen}
      onMouseEnter={() => setHover(true)}
      onMouseLeave={() => setHover(false)}
      onFocus={() => setHover(false)}
      title="Clic : mettre en avant · Double-clic : lire"
    >
      <span className="thumb">
        <ClipMedia clip={clip} preview={hover} />
        <span className="thumb-dur n">{clock(clip.duration_ms)}</span>
        {clip.trigger === "auto" && <span className="thumb-badge">AUTO</span>}
      </span>
      <span className="card-text">
        <span className="card-title">{clip.title}</span>
        <span className="card-meta">
          <span className="dot" style={{ background: g.color }} />
          {g.name} · {ago(clip.created_at_unix_ms)}
        </span>
      </span>
    </button>
  );
}

function Empty({ searching }: { searching: boolean }) {
  const { hotkey } = useStore();
  if (searching) {
    return (
      <div className="empty glass">
        <h2>Aucun clip trouvé</h2>
        <p>Essaie un autre mot ou un autre jeu.</p>
      </div>
    );
  }
  return (
    <div className="empty glass">
      <span className="empty-icon">
        <IconClips size={28} />
      </span>
      <h2>Ton premier clip t’attend</h2>
      <p>Kairos enregistre en continu sans rien écrire sur le disque. Quand tu fais une action qui mérite d’être gardée, appuie sur</p>
      {hotkey.length ? (
        <span className="keys">
          {hotkey.map((k) => (
            <span key={k} className="key">
              {k}
            </span>
          ))}
        </span>
      ) : (
        <span className="key">Clipper</span>
      )}
      <p>et les dernières minutes arrivent ici, prêtes à revoir et à partager.</p>
    </div>
  );
}
