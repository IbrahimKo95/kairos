# Journal de développement

À tenir à jour à chaque session (humain ou agent), pour pouvoir reprendre sans contexte.

## 2026-12-02 — Socle du moteur

Fait :
- Workspace Clean Architecture : `kairos-domain`, `kairos-application`, `kairos-infrastructure`,
  `kairos-ipc`, `kairosd`.
- Domaine : replay buffer (éviction par GOP, plafond mémoire, audio aligné), clips, sessions,
  événements, touches, règles d'auto-clip (déclenchement, prolongation pendant une série, durée
  plafonnée) et de titre automatique.
- Application : ports + cas d'usage (sessions, sauvegarde, événements, auto-clip, bibliothèque,
  timeline) testés avec des adaptateurs en mémoire.
- Infrastructure : SQLite (migrations, WAL), muxer MP4 H.264 + AAC multipiste sans réencodage
  (écriture atomique `.part` → `.mp4`), rangement des fichiers, config TOML, horloge monotone,
  correspondance de modèles (NCC) + module de jeu TOML, source de développement (rejoue des fichiers).
- IPC JSON v1 (socket Unix / named pipe), notifications `clip_saved`.
- Démon : composition, auto-clip toutes les 250 ms, arrêt propre.

Vérifié :
- 54 tests, clippy sans avertissement.
- Bout en bout : vrai binaire + IPC + flux ffmpeg → clips lus par ffprobe et décodés sans erreur,
  auto-clip sur triple kill.
- Release, 1080p60 12 Mbit/s : 0,45 % d'un cœur.

Non vérifié :
- Le serveur named pipe Windows (`kairos-ipc/src/server.rs`, module `platform` Windows) n'a pas été compilé.

Limites connues :
- Muxer : H.264 uniquement (le crate `mp4` n'écrit pas la config HEVC). HEVC → muxer maison ou autre crate.
- Pas de liste d'édition MP4 : l'audio doit être continu (silence encodé quand l'application se tait).

Prochaine étape : adaptateurs Windows, dans l'ordre de `docs/WINDOWS.md`.

## 2026-12-04 — Première compilation sous Windows

Machine : PC d'Ibrahim, Windows 11, Rust 1.99.1 (MSVC), ffmpeg 9.0.2.

Fait :
- Le workspace compile sous Windows sans modification du code métier.
- Le test de bout en bout (`kairosd/tests/e2e.rs`) tournait seulement sous Unix. Il tourne
  maintenant aussi sous Windows : le client ouvre le named pipe comme un fichier.
- Suppression d'un import inutilisé (`PathBuf`) dans `kairos-ipc/src/server.rs`, signalé seulement
  sous Windows.
- Maquette de l'interface validée (proposition C « Verre ») : voir `kairos-ui/README.md`.

Vérifié :
- `cargo test --workspace` : 54 tests OK, aucun avertissement de compilation.
- Le serveur named pipe Windows marche de bout en bout : vrai binaire, IPC, clips MP4 lus par
  ffprobe, auto-clip sur triple kill.
- Binaire release `kairosd.exe` : 4,1 Mo.
- `cargo clippy --workspace --all-targets` : aucun avertissement.

Limite connue :
- Le test de bout en bout ne peut pas mettre de délai de lecture sur le pipe sous Windows : un
  démon muet bloquerait le test au lieu de le faire échouer.

## 2026-12-04 — Capture vidéo Windows

Fait :
- Module `kairos-infrastructure/src/windows/` (`windows` 0.101) : capture de l'écran principal par
  Windows Graphics Capture, conversion BGRA → NV12 par le processeur vidéo D3D11, encodage H.264
  par Media Foundation. Tout reste sur le GPU.
- Encodeur choisi au démarrage pour **n'importe quelle carte** : encodeurs matériels du fabricant
  de la carte d'abord (NVENC, AMF, Quick Sync), puis les autres, puis l'encodeur logiciel de
  Windows. `KAIROS_ENCODER=software` force le repli pour le tester.
- `WindowsCaptureSource` branchée par défaut dans `kairosd` ; nouvelle section `[video]` (fps,
  hauteur maximale, débit).
- Lint `unsafe_code` du workspace passé de `forbid` à `deny`, et `#![forbid(unsafe_code)]` dans
  chaque crate sauf l'infrastructure, où seul le module `windows` l'autorise.
- Test `tests/windows_capture.rs` (ignoré par défaut) sur la vraie capture.

Corrigé en route :
- Première version à ~32 i/s au lieu de 60 : l'encodeur asynchrone ne redemande une image
  qu'après qu'on a lu la précédente, et la boucle sondait ses événements au mauvais moment. Un
  thread lit maintenant la file d'événements en bloquant, la boucle attend « tick ou événement ».
- Horodatages bruités (gigue du réveil) : on prend le temps prévu du tick.

Vérifié (machine de test, AMD, encodeur trouvé : `AMDh264Encoder`) :
- Clip 1080p60 : 60 i/s exactes, écart constant de 16,7 ms, image clé toutes les 2,00 s, profil
  High, BT.709, décodage complet sans erreur, couleurs correctes.
- Charge : **≈ 1 % du processeur** (5,8 % d'un cœur), 108 Mo de mémoire avec le buffer.
- Repli logiciel : même qualité de flux, mais ≈ 13 % du processeur en 1080p60.
- 56 tests + le test de capture réelle (matériel et logiciel), clippy sans avertissement.

Non vérifié :
- Cartes NVIDIA et Intel, portables à deux GPU : le code ne dépend d'aucun fabricant, mais il
  faut un essai sur ces machines.
- Impact en jeu (1 % low avec et sans Kairos).

Limites connues :
- Capture de l'écran principal seulement (la fenêtre du jeu viendra avec la détection du jeu).
- Repli logiciel coûteux : il faudra baisser définition et fps automatiquement.
- (Résolu le même jour : `rustfmt` installé, workspace formaté avec `cargo fmt`.)

Prochaine étape : audio par application (WASAPI process loopback → AAC), `docs/WINDOWS.md` §2.

## 2026-12-04 — Audio par application

Fait :
- `kairos-infrastructure/src/audio.rs` : `PcmTimeline`, flux PCM continu calé sur l'horloge du
  moteur (silence dans les trous, données en retard coupées, 10 ms de tolérance). 5 tests.
- `windows/audio/` : capture WASAPI par application (process loopback), du son du PC (repli) et
  du micro, recherche des processus toutes les 2 s, encodeur AAC de Windows, un thread
  `kairos-audio` pour toutes les pistes.
- Pistes par défaut : Jeu (Valorant, LoL, CS2), Discord, Navigateur ; micro en option. Section
  `[audio]` dans `kairos.toml`.
- Outils Media Foundation communs aux deux encodeurs regroupés dans `windows/mf.rs`.
- Dépendances : `windows-core` (exigé par la macro `implement`) et `windows-version`.

Corrigé en route :
- Plantage (corruption du tas, `0xC0000374`) à l'ouverture d'une capture par application : le
  `PROPVARIANT` des paramètres appelait `PropVariantClear` en étant libéré, qui rendait au tas un
  bloc vivant sur la pile. Il n'est plus jamais libéré (`ManuallyDrop`).

Vérifié (machine de test) :
- Clip avec 1 piste vidéo + 4 pistes AAC (ffplay, Discord, navigateur, micro), décodage complet
  sans erreur. Applications trouvées toutes seules, y compris lancées après le démarrage.
- Synchro mesurée (vidéo de test flash + bip simultanés) : son en avance de **17 ms** en moyenne
  (±8 ms) par application ; 30 à 55 ms en mode « Son du PC ».
- Charge : **≈ 1,6 % du processeur** pour vidéo 1080p60 + 4 pistes (vidéo seule : 1 %).
- Repli « Son du PC » forcé (`KAIROS_AUDIO=system`) : marche.
- 64 tests + 2 tests de capture réelle (vidéo ; continuité et alignement d'une piste muette).

Non vérifié :
- Le son du micro : la capture s'ouvre bien, mais le micro était coupé pendant le test (piste
  silencieuse, attendu). À revérifier micro ouvert.
- Un vrai Windows 10 ancien (le repli a été forcé, pas observé).
- Le son d'un vrai jeu.

Prochaine étape : raccourci clavier (`docs/WINDOWS.md` §3).

## 2026-12-04 — Raccourci clavier

Décidé avec Ibrahim : raccourci d'abord (court, et il permet de tester Kairos en jeu), puis une
partie de test, puis l'interface.

Fait :
- `kairos-infrastructure/src/hotkey.rs` : lecture des raccourcis (`"Alt+F8"`, `"Ctrl+Shift+K"`,
  `"F9"`…), refus des combinaisons qui voleraient la frappe. Section `[hotkeys]` (défaut Alt+F8,
  chaîne vide = désactivé).
- `windows/hotkey.rs` : `HotkeyListener` (`RegisterHotKey`, thread à boucle de messages,
  libéré proprement par `WM_QUIT`).
- `kairosd` : un appui sauvegarde un clip (`ClipTrigger::Hotkey`) sur un thread de travail.

Vérifié :
- Appuis simulés (`SendInput`) : chaque appui crée un clip lisible (vidéo + pistes audio), marqué
  `hotkey` dans la base, ≈ 50 ms après l'appui.
- Raccourci déjà pris (second démon) : avertissement clair, l'enregistrement continue.
- 68 tests, clippy et fmt propres.

Non vérifié : appui réel pendant une partie (à faire lors de la partie de test).

## 2026-12-04 — Interface de bureau (première version)

Demandé par Ibrahim : « Attaque l'interface ». Base : maquette C « Verre » validée.

Fait (`kairos-ui/`, à côté de `kairos-engine/`) :
- Tauri 2 + React 19 + TypeScript + Vite, police Plus Jakarta Sans embarquée (pas de réseau).
  Fenêtre sans bordure système, boutons de fenêtre et zone de déplacement maison.
- Pont Rust (`src-tauri/src/bridge.rs`) : une connexion au named pipe du moteur, requêtes
  `ipc_call(method, params)` avec réponse par `id`, notifications relayées en événements
  (`kairos://push`), état de connexion (`kairos://connection`), reconnexion toutes les secondes.
  `KAIROS_IPC_NAME` pour viser un moteur de test.
- Fichiers (`src-tauri/src/files.rs`) : seuls les chemins de clips donnés par le moteur sont
  lisibles (portée du protocole asset ajoutée au vol) ; export par « Enregistrer sous »,
  copie du fichier dans le presse-papiers (CF_HDROP : Ctrl+V dans Discord colle la vidéo),
  ouverture de l'Explorateur sur le clip.
- Écrans : Mes clips (dernier clip en grand, fond flouté tiré de son image, recherche, filtre
  par jeu, aperçu animé au survol), Lecteur (commandes maison, clavier, plein écran, frise des
  kills/morts/objectifs cliquable, pistes audio séparées activables, renommer, supprimer avec
  confirmation), Sessions (par jour, clips placés sur la durée de la partie), Jeux (clips par
  jeu, règle d'auto-clip modifiable en direct), Réglages (valeurs actuelles, en lecture seule).
- Miniatures extraites de la vidéo par l'interface (JPEG en mémoire, 2 à la fois, nouvel essai
  si l'image n'est pas encore décodée).
- Pistes audio dans le lecteur : WebView2 lancé avec `--enable-blink-features=AudioVideoTracks`.

Vérifié (moteur en mode dev, flux généré, données isolées, IPC `kairos-ui-test`) :
- Statut en direct (anneau du buffer, jeu de la session), 4 écrans avec données réelles.
- Lecture d'un clip 1280×720, frise avec 4 kills et une mort, renommage, copie du fichier
  (liste de fichiers du presse-papiers correcte), chemin hors clips refusé.
- Moteur arrêté : bandeau et bouton Clipper désactivé ; moteur relancé : reconnexion seule.
- Clip sauvé par un autre client : il apparaît aussitôt (notification `clip_saved`).
- `tsc` sans erreur ; côté Rust 3 tests, clippy propre.

Non vérifié : l'export (boîte « Enregistrer sous » non ouverte pendant les tests), plusieurs
pistes audio dans le lecteur (le mode dev n'en a qu'une), un vrai jeu, l'installateur.

Limites connues :
- Réglages en lecture seule : il faut `config.get` / `config.set` dans l'IPC.
- Raccourci affiché « Alt F8 » en dur (le moteur ne l'expose pas encore).
- Choix d'auto-clip perdus au redémarrage du moteur (non écrits dans `kairos.toml`).
- Pas encore de lien de partage ni de superposition en jeu.

## 2026-12-04 — Réglages modifiables depuis l'interface

Fait :
- IPC `config.get` / `config.set` (`kairos-ipc/src/settings.rs`) : l'IPC ne connaît que le
  port `SettingsPort` ; c'est `kairosd` (`src/settings.rs`) qui lit, valide (`AppConfig::validate`,
  bornes lisibles), écrit `kairos.toml` et répond `restart_required` si une section lue au
  démarrage (buffer, clips, vidéo, audio, IPC) a changé. Sans port : code `unsupported`.
- Appliqué à chaud : l'auto-clip, et le raccourci (`kairosd/src/hotkey.rs`, `HotkeySlot`) ;
  s'il est déjà pris par une autre application, l'ancien est remis et le réglage refusé.
- `[[audio.apps]]` : champ `enabled` (vrai par défaut) pour couper une piste sans la perdre.
- Interface : Réglages éditables (durée en mémoire, durée d'un clip, qualité, i/s, débit,
  raccourci capturé au clavier, pistes audio, micro, débit audio, dossier des clips), bandeau
  « au prochain démarrage », raccourci réel affiché partout, auto-clip enregistré dans le
  fichier. Le plafond mémoire du buffer suit la durée et la qualité choisies.

Vérifié :
- Test de bout en bout : `config.get`, refus de `fps = 0`, écriture de `fps = 30`,
  `restart_required`, auto-clip appliqué tout de suite. 71 tests, clippy et fmt propres.
- Dans l'interface (moteur de test) : durée 1 min, raccourci Ctrl+Maj+K (un appui simulé sauve
  un clip sans redémarrage), piste Navigateur coupée, seuil Double : tout est dans
  `kairos.toml`. Après redémarrage du moteur : buffer à 60 s, Ctrl+Maj+K actif, plus de bandeau.

Non vérifié : refus d'un raccourci déjà pris par une autre application (pas de conflit
reproduit), changement de dossier par la boîte de choix (non ouverte pendant les tests).

## 2026-12-04 — L'application lance et surveille le moteur

Fait :
- IPC `engine.shutdown` : réponse `{stopping: true}` puis arrêt propre (même chemin que
  Ctrl+C : capture coupée, session close, journal « moteur arrêté »). `hello` donne le `pid`.
- Moteur : un seul par dossier de données (verrou `kairosd.lock`, rendu par le système même
  après un plantage) ; un second s'arrête avant de toucher à la base. Au démarrage, les
  sessions laissées ouvertes par un plantage sont closes à leur dernier instant connu (clip,
  événement ou touche). Journal sans codes couleur hors terminal. MSRV 1.89 (`File::try_lock`).
- Interface (`src-tauri/src/engine.rs`) : `kairosd.exe` embarqué (`externalBin`, copié par
  `scripts/engine.mjs`), lancé sans fenêtre à l'ouverture s'il ne répond pas, sortie dans
  `logs/kairosd.log`. Fin inattendue : état « planté » avec la dernière erreur du journal ;
  relance automatique une fois s'il tournait depuis au moins une minute (pas de boucle).
  Redémarrer = `engine.shutdown`, attente de la fin du processus par son pid, relance.
- Écrans : bandeau selon l'état (démarrage, arrêt, planté avec « Voir le journal », introuvable),
  bouton « Redémarrer maintenant » quand des réglages l'exigent, onglet Réglages → Moteur
  (démarrer, redémarrer, arrêter, ouvrir le journal).

Vérifié (moteur de test, données isolées) :
- 73 tests moteur (dont le bout en bout : `pid` de `hello`, arrêt par `engine.shutdown` avec
  code de sortie 0), 5 côté interface, clippy et fmt propres.
- Ouverture : moteur lancé tout seul, journal lisible. Moteur tué : bandeau « s'est arrêté
  sans prévenir (code -1) », « Redémarrer » le relance. Buffer passé à 2 min puis « Redémarrer
  maintenant » : nouveau processus, 120 s appliqués, bandeau disparu, ancienne session close.
  Arrêter / Démarrer depuis l'onglet Moteur. Fenêtre fermée : le moteur continue ; rouverte :
  reconnexion au même processus, pas de second moteur. Second moteur lancé à la main : refusé
  (« un autre moteur Kairos tourne déjà »). Moteur absent : « Moteur Kairos introuvable ».
  Moteur lancé par l'app tué après plus d'une minute : relancé seul.

Non vérifié : l'installateur (le moteur doit être à côté de `Kairos.exe` une fois installé),
une vraie partie.

Limites connues :
- Fermer la fenêtre laisse le moteur tourner sans rien de visible : il faudra une icône dans la
  zone de notification (et « Quitter Kairos »), puis le lancement avec Windows (à demander avant
  de toucher au registre).
- Un moteur lancé à la main (pas par l'application) qui s'arrête n'est pas relancé : l'interface
  ne peut pas savoir s'il a planté.

## 2026-12-04 — Tous les jeux reconnus, sans liste écrite à la main

Pourquoi : l'interface connaissait 3 jeux écrits en dur. Une API d'images (IGDB) a été écartée
pour l'instant : usage commercial soumis à un accord, clé secrète impossible à mettre dans
l'application (il faudra notre serveur). On lit plutôt le jeu sur le PC.

Fait :
- Domaine `Game` (id, nom, icône PNG, dernière partie) ; port `GameCatalog` ; table SQLite
  `games` (migration v2) ; cas d'usage `FollowGame` : un jeu reconnu ouvre sa session, sa
  fermeture la clôt et ouvre une session « hors jeu » (le raccourci reste utilisable).
- Règles (`kairos-infrastructure/src/games.rs`, testées partout) : un jeu = programme au
  premier plan en plein écran (ou fenêtre sans bord), ou installé dans une bibliothèque
  (Steam, Epic, Riot, Xbox, GOG, Ubisoft, EA) et couvrant 60 % de l'écran ; jamais les
  navigateurs, lecteurs vidéo, lanceurs, Discord, OBS, Windows… Nom : dossier de la
  bibliothèque, sinon nom de produit puis description de l'exécutable (sauf « UnrealGame »…),
  sinon le nom du fichier nettoyé. Valorant, LoL et CS2 gardent leur identifiant (intégrations).
- Windows (`windows/games.rs`) : regard toutes les 2 s, jeu annoncé après deux regards
  concordants, suivi par son processus (fermé quand il se termine, pas sur Alt+Tab). Icône
  256 px lue par le Shell, convertie en PNG. La piste audio « Jeu » suit le jeu reconnu.
- IPC `games.list` (icône en URL `data:`). Désactivé avec `--game` (développement).
- Interface : catalogue dynamique, couleur de chaque jeu tirée de son icône, icône dans Jeux,
  Sessions et la carte d'enregistrement, jeux triés par dernière partie, sessions hors jeu sans
  clip masquées.

Vérifié :
- 82 tests (règles de reconnaissance, catalogue SQLite, suivi de session, base64, icône et nom
  lus sur `notepad.exe`), clippy et fmt propres.
- Faux jeu (copie de `ffplay` dans `steamapps\common\Kairos Test Game\`, plein écran) :
  reconnu en ~4 s sous le nom « Kairos Test Game » avec son icône, session ouverte, clip rangé
  dans `clips\kairos_test_game\`, fermeture détectée, session hors jeu ensuite, heure de fin
  retenue. Jeux, Sessions et la carte d'enregistrement affichent nom, icône et couleur.

Non vérifié : un vrai jeu (exclusif plein écran, anti-triche, jeu Xbox protégé dont l'icône
peut être illisible), la piste audio « Jeu » sur un jeu non listé (le test tournait sans son).

Limites connues :
- Un clip fait juste après avoir quitté le jeu tombe dans la session hors jeu.
- Pochettes et visuels plus riches : plus tard, par notre serveur (IGDB ou autre, avec accord).


## 2026-12-04 — Version 1.0.0 : présentation, animations, installateur

- Lancement animé (`components/Splash.tsx`) : le K se trace, le point orange s'allume, le nom
  apparaît, puis l'app se dévoile (~1,6 s ; 150 ms si Windows demande moins d'animations).
- Présentation au premier lancement (`screens/Onboarding.tsx`, drapeau `kairos.onboarding.v1`
  dans le stockage local) en 6 étapes : accueil, raccourci (à essayer pour de vrai, ou à
  changer), qualité (Fluide 720p60, Équilibré 1080p60, Haute qualité 1440p60) et durée gardée en
  mémoire, pistes audio et micro, dossier des clips, fin. Chaque choix est écrit tout de suite
  par `config.set` ; s'il faut redémarrer le moteur, c'est fait en sortant. « Revoir la
  présentation » dans Réglages → Moteur.
- Animations : listes (clips, jeux, sessions) qui arrivent en cascade, pastille de navigation
  qui glisse d'un onglet à l'autre, carte d'enregistrement qui s'allume quand un clip est gardé,
  survol des cartes. Tout respecte « moins d'animations » de Windows.
- Version 1.0.0 partout (UI, Tauri, moteur). Installateur NSIS en français, installation par
  utilisateur (pas besoin d'être administrateur) :
  `kairos-ui/src-tauri/target/release/bundle/nsis/Kairos_1.0.0_x64-setup.exe` (~3 Mo), qui
  contient `kairos-ui.exe` et `kairosd.exe` côte à côte.

Vérifié : sur le moteur de test, lancement, les 6 étapes, sortie vers Mes clips, cascade,
pastille et flash après un clip (captures). L'exe release charge l'interface et trouve le moteur
embarqué à côté de lui.

Non vérifié : l'installation elle-même sur un autre PC (et le premier lancement installé), un
vrai jeu.

Limites de la V1 :
- Installateur non signé : Windows SmartScreen avertit (« Informations complémentaires » →
  « Exécuter quand même »). Il faudra un certificat de signature de code.
- Pas d'icône dans la zone de notification ni de lancement avec Windows : on ouvre Kairos une
  fois, puis le moteur continue même fenêtre fermée, jusqu'au redémarrage du PC.

## 2026-12-05 — Version 1.1.0 : Kairos près de l'horloge, parties enregistrées en entier

Kairos dans Windows (`kairos-ui/src-tauri/src/desktop.rs`) :
- Icône dans la zone de notification : clic = ouvrir, menu « Ouvrir Kairos », « Garder un
  clip », « Quitter Kairos » (arrête le moteur puis l'app).
- Fermer la fenêtre la cache (réglage « Garder Kairos près de l'horloge », actif par défaut) ;
  désactivé, fermer quitte tout, moteur compris.
- Lancement avec Windows : valeur `Kairos` dans `HKCU\…\CurrentVersion\Run`, avec `--hidden`
  (seule l'icône apparaît). Proposé seulement par la version installée ; l'inscription suit
  l'exécutable s'il change de place.
- Instance unique (`tauri-plugin-single-instance`) : relancer Kairos ramène sa fenêtre.
- Réglages → Windows, et une étape « Windows » dans la présentation (7 étapes).

Parties enregistrées en entier, au choix par jeu :
- Réglage `[matches] record = ["league_of_legends", …]`, appliqué tout de suite (même à la
  partie en cours). Interface : Jeux → « Chaque partie en entier », avec la place estimée par
  heure de jeu.
- `RecordMatches` (application) : une partie = une session de jeu ; elle commence à la première
  image clé, les pistes audio au même instant. À la fin de la session (jeu fermé, réglage
  retiré, arrêt du moteur), elle devient un clip « Partie complète » (déclencheur `match`). Moins
  de 20 s : rien n'est gardé.
- `Mp4StreamMuxer` (infrastructure) : le chemin chaud envoie le paquet sur un canal ; un thread
  écrit le MP4 au fil de l'eau (`.part`, renommé à la fin). Aucun réencodage, aucun travail de
  plus pour la carte graphique.
- Le salon de League of Legends (`LeagueClientUx.exe`…) n'est plus pris pour un jeu : seule la
  partie (`League of Legends.exe`) ouvre une session, donc un enregistrement par partie.
- `status.match_recording` ; la carte d'enregistrement affiche « Partie enregistrée en entier ».

Vérifié :
- 88 tests (4 nouveaux cas d'usage, écriture continue sur un vrai flux relu par ffprobe et
  décodée sans erreur, abandon sans fichier), clippy et fmt propres.
- Sur le moteur de test : réglage activé en pleine partie → enregistrement immédiat, coupé
  35 s plus tard → clip « Partie complète » de 34,6 s (vidéo et audio de même durée, décodage
  complet sans erreur), rangé dans `valorant\<jour>\`.
- Fermer la fenêtre la cache (processus vivants) ; relancer l'exe ramène la fenêtre ; Quitter
  arrête le moteur puis l'app ; `app.json` écrit.

Non vérifié :
- L'inscription au démarrage de Windows (écriture dans le registre non faite pendant les tests) :
  à essayer depuis la version installée.
- Le menu de l'icône près de l'horloge (mêmes fonctions que celles testées).
- Une vraie partie de LoL.

Limites :
- Si le moteur plante en pleine partie, le `.part` n'est pas lisible (l'index du MP4 s'écrit à
  la fin).
- Pas encore de nettoyage automatique : une heure de jeu prend environ 6 Go en 1080p60.

## 2026-12-05 — Version 1.1.1 : l'installateur arrête Kairos lui-même

Installer la 1.1.0 par-dessus la 1.0.0 échouait sur `kairosd.exe` (« erreur lors de l'ouverture
du fichier en écriture ») : le moteur tourne même fenêtre fermée.

- Crochets NSIS (`kairos-ui/src-tauri/windows/hooks.nsh`, `installerHooks`) avant
  l'installation et avant la désinstallation : `stop-kairos.ps1` arrête les processus de ce
  dossier d'installation seulement. D'abord l'interface (elle relancerait le moteur), puis le
  moteur par `engine.shutdown` sur le canal `kairos` (partie en cours finalisée, session close),
  enfin de force s'il ne répond pas.
- Vérifié sur une fausse installation (moteur de test enregistrant une partie entière, faux
  `kairos-ui.exe`) : arrêt propre en ~1 s avec la partie gardée, arrêt forcé en ~3 s quand le
  canal ne répond pas, l'exécutable se remplace ensuite. Script embarqué dans
  `Kairos_1.1.1_x64-setup.exe`.
- Non vérifié : l'installateur lui-même sur une installation réelle (prochaine mise à jour).
- La page « Déjà installé » (désinstaller avant d'installer ou non) vient du modèle de Tauri et
  reste affichée pour une installation manuelle ; les deux choix gardent clips et réglages
  (`Videos\Kairos`, `%APPDATA%\Kairos`).

## 2026-12-05 — Version 1.1.2 : la partie de LoL commence avec la partie, pas avec le Riot Client

Constaté en vraie partie : la première « Partie complète » a commencé au lancement de LoL, pas
au début de la partie. Le Riot Client (`Riot Client.exe`) était installé sous
`Riot Games\League of Legends\Riot Client\…` : son dossier de bibliothèque le faisait reconnaître
comme `league_of_legends`. La partie (`League of Legends.exe`) arrivait ensuite sur la même
session, déjà en cours d'enregistrement. La deuxième partie, sans Riot Client au premier plan,
était correcte.

- `Riot Client.exe` rejoint les programmes qui ne sont jamais des jeux.
- Règle générale : dans le dossier d'un jeu intégré (LoL, Valorant, CS2), seul l'exécutable du
  jeu est un jeu ; lanceur, salon, patcheur et le reste ne le sont pas.
- Tests ajoutés (Riot Client rangé dans LoL ou à part, salon, autre exécutable de Valorant).
- Non vérifié : une vraie partie avec la 1.1.2.

## 2026-12-05 — Version 1.1.3 : toutes les pistes audio s'entendent ensemble dans le lecteur

Constaté : dans le lecteur, une seule piste jouait à la fois (activer le micro coupait Discord,
réactiver Discord coupait le micro), et seule la première était active à l'ouverture. Cause : un
élément `<video>` de Chromium/WebView2 ne joue qu'une piste audio (`audioTracks`) à la fois.

- `kairos-ui/src/screens/Player.tsx` : un clip à plusieurs pistes a un lecteur audio caché par
  piste (chacun n'active que la sienne), calé sur la vidéo devenue muette : lecture, pause,
  attente de chargement, recherche, et recalage toutes les 500 ms au-delà de 80 ms d'écart.
- Toutes les pistes sont actives à l'ouverture ; chaque interrupteur ne coupe que la sienne ; le
  bouton son coupe tout en gardant les choix. Clip à une piste : la vidéo joue le son seule.
- Libellé technique « SoundHandler » remplacé par « Piste n » quand le nom manque.
- Vérifié dans la WebView2 (clip de test à 3 pistes) : 3 lecteurs en lecture, une piste chacun,
  écart < 0,06 s ; interrupteurs, coupure, pause, recherche ; retour au son de la vidéo sur un
  clip à une piste.
- Non vérifié à l'oreille : l'état des lecteurs a été lu par les DevTools, pas écouté.

## 2026-12-05 — Version 1.1.4 : l'installateur arrête vraiment le moteur

Constaté en installant la 1.1.3 par-dessus la 1.1.1 : « erreur lors de l'ouverture du fichier en
écriture » sur `kairosd.exe`. Le crochet tournait, mais ne voyait pas le moteur.

Cause : l'installateur NSIS est un programme 32 bits, donc `powershell.exe` était le PowerShell
32 bits (`SysWOW64`). Là, `Get-Process` ne donne pas le chemin d'un processus 64 bits : le
script ne reconnaissait ni le moteur ni l'interface et s'arrêtait sans rien faire (l'interface
était fermée par le modèle de Tauri). Le test de la 1.1.1 lançait le script en 64 bits.

- `stop-kairos.ps1` lit les chemins par CIM (`Win32_Process.ExecutablePath`), qui marche en 32 et
  64 bits, et attend que le moteur ait disparu avant de rendre la main.
- `hooks.nsh` lance le PowerShell 64 bits (`$WINDIR\Sysnative\…`) quand il existe, et rend
  `$0` et `$1` comme il les a trouvés.
- Vérifié en 32 bits sur une fausse installation : arrêt propre par le canal (3,8 s), vrai
  `hooks.nsh` compilé par `makensis` dans un mini-installateur 32 bits (2,3 s, registres
  intacts), arrêt forcé quand le canal ne répond pas (5,2 s).
- Non vérifié : l'installateur complet sur l'installation réelle (la prochaine mise à jour).
  La mise à jour vers la 1.1.4 utilise déjà le nouveau crochet (il vient de l'installateur lancé).
