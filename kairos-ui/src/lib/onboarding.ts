// Présentation du premier lancement : vue une fois, à revoir depuis les Réglages.
const KEY = "kairos.onboarding.v1";
const listeners = new Set<(done: boolean) => void>();

export const onboarding = {
  done: (): boolean => localStorage.getItem(KEY) === "done",
  finish(): void {
    localStorage.setItem(KEY, "done");
    listeners.forEach((l) => l(true));
  },
  /** Relance la présentation (Réglages → Moteur). */
  replay(): void {
    localStorage.removeItem(KEY);
    listeners.forEach((l) => l(false));
  },
  onChange(listener: (done: boolean) => void): () => void {
    listeners.add(listener);
    return () => listeners.delete(listener);
  },
};
