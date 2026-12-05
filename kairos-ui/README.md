# Kairos — interface de bureau

Tauri 2 + React + TypeScript. Direction artistique « Verre » (maquette C validée).
L'interface n'enregistre rien elle-même : elle affiche et pilote le moteur `kairosd` par son
IPC locale (named pipe `\.\pipe\kairos`) et se reconnecte toute seule s'il redémarre.
Le moteur est embarqué : l'application le lance sans fenêtre à l'ouverture s'il ne tourne pas,
le surveille, et peut l'arrêter ou le redémarrer (Réglages → Moteur). Fermer la fenêtre la cache
près de l'horloge (réglable) ; « Quitter Kairos » arrête le moteur puis l'application. Lancé avec
Windows, Kairos démarre caché (`--hidden`) ; relancé, il ramène sa fenêtre (instance unique). Journal : `%APPDATA%\Kairos\logs\kairosd.log` (le précédent en
`kairosd.1.log`).

## Lancer

```powershell
npm install
npm run tauri dev
```

`npm run dev` et `npm run build` compilent d'abord le moteur en release et le copient dans
`src-tauri/binaries/` (`scripts/engine.mjs`) ; Tauri le dépose à côté de l'application
(`externalBin`). Le moteur lancé par l'application survit à sa fermeture : arrête-le
(Réglages → Moteur) avant de recompiler, sinon la copie de `kairosd.exe` échoue.

Variables de développement :
- `KAIROS_IPC_NAME` : canal visé (et donné au moteur lancé), ex. `kairos-ui-test`.
- `KAIROS_ENGINE` : chemin d'un autre `kairosd.exe`.
- `KAIROS_ENGINE_ARGS` (builds de debug seulement) : arguments du moteur lancé, ex. un flux
  de test (`--data-dir … --dev-video … --dev-audio …`) ; le journal va alors dans
  `<data-dir>/logs`.
- `KAIROS_SKIP_ENGINE_BUILD=1` : copie le moteur sans le recompiler.

Installateur Windows : `npm run tauri build` → `src-tauri/target/release/bundle/nsis/`
(NSIS, en français, installation par utilisateur ; non signé pour l'instant).
Avant d'installer une mise à jour ou de désinstaller, l'installateur arrête Kairos
(`src-tauri/windows/hooks.nsh` → `stop-kairos.ps1`) : l'interface, puis le moteur proprement
par l'IPC (la partie en cours est finalisée), de force s'il ne répond pas.

## Organisation

- `src-tauri/src/bridge.rs` : connexion à l'IPC, `ipc_call`, événements `kairos://push` et
  `kairos://connection`.
- `src-tauri/src/desktop.rs` : icône près de l'horloge, fermeture, lancement avec Windows (clé
  `Run` de l'utilisateur, version installée seulement), réglages de l'app dans `app.json`.
- `src-tauri/src/engine.rs` : moteur embarqué (lancement, surveillance, arrêt par
  `engine.shutdown`, redémarrage), événement `kairos://engine`.
- `src-tauri/src/files.rs` : lecture, export, copie et affichage des fichiers de clips ; seuls
  les chemins donnés par le moteur sont acceptés.
- `src/lib/engine.ts` : client typé du protocole v1 (mêmes noms que `kairos-ipc`).
- `src/lib/games.ts` : catalogue des jeux reçu du moteur (`games.list`), couleur de chaque jeu
  tirée de son icône ; aucun jeu écrit en dur.
- `src/lib/store.tsx` : état partagé (connexion, statut, clips, sessions, toasts).
- `src/screens/` : Mes clips, Lecteur, Sessions, Jeux, Réglages (modifiables : `config.get` / `config.set`),
  Présentation du premier lancement (`Onboarding.tsx`, drapeau `kairos.onboarding.v1` dans le
  stockage local ; « Revoir » dans Réglages → Moteur).
- `src/components/Splash.tsx` : animation de lancement.
- `src/styles.css` : jetons et composants « Verre ».
