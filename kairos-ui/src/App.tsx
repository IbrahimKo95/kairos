import { useEffect, useState } from "react";
import { Backdrop, Sidebar, TitleBar, Toasts, type ScreenId } from "./components/Chrome";
import { Splash } from "./components/Splash";
import type { Clip } from "./lib/engine";
import { onboarding } from "./lib/onboarding";
import { useStore } from "./lib/store";
import { ClipsScreen } from "./screens/Clips";
import { Onboarding } from "./screens/Onboarding";
import { GamesScreen } from "./screens/Games";
import { PlayerScreen } from "./screens/Player";
import { SessionsScreen } from "./screens/Sessions";
import { SettingsScreen } from "./screens/Settings";

export function App() {
  const { clips } = useStore();
  const [screen, setScreen] = useState<ScreenId>("clips");
  const [playing, setPlaying] = useState<Clip | null>(null);
  const [featuredId, setFeaturedId] = useState<number | null>(null);
  const [launching, setLaunching] = useState(true);
  const [welcomed, setWelcomed] = useState(onboarding.done);
  useEffect(
    () =>
      onboarding.onChange((done) => {
        setWelcomed(done);
        if (done) {
          setPlaying(null);
          setScreen("clips");
        }
      }),
    [],
  );

  const featured = clips.find((c) => c.id === featuredId) ?? clips[0] ?? null;
  const backdrop = playing ?? featured;

  const open = (clip: Clip) => {
    setFeaturedId(clip.id);
    setPlaying(clip);
    setScreen("clips");
  };
  const navigate = (s: ScreenId) => {
    setPlaying(null);
    setScreen(s);
  };

  return (
    <div className={`app${launching ? " launching" : ""}`}>
      <Backdrop clip={welcomed ? backdrop : null} />
      <div className="frame">
        <TitleBar />
        {!welcomed ? (
          !launching && <Onboarding />
        ) : (
          <div className="body">
            <Sidebar current={screen} onNavigate={navigate} />
            {playing ? (
              <PlayerScreen key={playing.id} clip={playing} onBack={() => setPlaying(null)} />
            ) : screen === "clips" ? (
              <ClipsScreen featured={featured} onFeature={(c) => setFeaturedId(c.id)} onOpen={open} />
            ) : screen === "sessions" ? (
              <SessionsScreen onOpen={open} />
            ) : screen === "games" ? (
              <GamesScreen onShowClips={open} />
            ) : (
              <SettingsScreen />
            )}
          </div>
        )}
      </div>
      <Toasts />
      {launching && <Splash onDone={() => setLaunching(false)} />}
    </div>
  );
}
