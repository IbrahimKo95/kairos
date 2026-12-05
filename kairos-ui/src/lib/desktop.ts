// Réglages de Kairos dans Windows (zone de notification, lancement au démarrage), gardés par
// l'application elle-même : ils marchent même moteur arrêté.
import { useCallback, useEffect, useState } from "react";
import { desktop, type DesktopSettings } from "./engine";
import { useStore } from "./store";

export function useDesktop(): [DesktopSettings | null, (change: { close_to_tray?: boolean; open_at_login?: boolean }) => Promise<boolean>] {
  const { notify } = useStore();
  const [settings, setSettings] = useState<DesktopSettings | null>(null);
  useEffect(() => {
    desktop.get().then(setSettings, () => {});
  }, []);
  const change = useCallback(
    async (next: { close_to_tray?: boolean; open_at_login?: boolean }) => {
      try {
        setSettings(await desktop.set(next));
        return true;
      } catch (e) {
        notify((e as Error).message, "error");
        return false;
      }
    },
    [notify],
  );
  return [settings, change];
}
