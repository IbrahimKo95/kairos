// Prépare le moteur embarqué : compile kairosd (release) et le copie là où Tauri l'attend
// (`externalBin` : src-tauri/binaries/kairosd-<cible>.exe). Tauri le dépose ensuite à côté
// de l'application, en développement comme dans l'installeur.
// Lancé avant `vite` (npm run dev) et avant le build.
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ui = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const engine = resolve(ui, "../kairos-engine");
const ext = process.platform === "win32" ? ".exe" : "";

if (!process.env.KAIROS_SKIP_ENGINE_BUILD) {
  execFileSync("cargo", ["build", "--release", "-p", "kairosd"], { cwd: engine, stdio: "inherit" });
}

const host = /^host: (.+)$/m.exec(execFileSync("rustc", ["-vV"]).toString())?.[1]?.trim();
if (!host) throw new Error("cible Rust introuvable (rustc -vV)");

const from = join(engine, "target", "release", `kairosd${ext}`);
const to = join(ui, "src-tauri", "binaries", `kairosd-${host}${ext}`);
const same = (() => {
  try {
    const a = statSync(from);
    const b = statSync(to);
    return a.size === b.size && a.mtimeMs <= b.mtimeMs;
  } catch {
    return false;
  }
})();
if (!same) {
  mkdirSync(dirname(to), { recursive: true });
  copyFileSync(from, to);
  console.log(`moteur copié : ${to}`);
}
