# Adaptateurs Windows

Le reste du moteur est prêt : chaque étape consiste à écrire un **adaptateur** qui implémente un
port existant. Aucun cas d'usage ni règle métier ne doit changer.

Emplacement : `crates/kairos-infrastructure/src/windows/`, compilé seulement sous Windows, avec la
dépendance `windows = "0.101"`. C'est le seul module où `unsafe` est permis (`#![allow(unsafe_code)]`
local ; ailleurs le workspace le refuse et chaque crate le verrouille par `#![forbid(unsafe_code)]`).
Chaque bloc `unsafe` porte un commentaire `// SAFETY`.

**Kairos doit marcher sur tous les PC Windows 10/11**, quelle que soit la carte graphique (NVIDIA,
AMD, Intel, portables à deux GPU). On ne code jamais en dur un fabricant, un modèle ou une
résolution. Le PC de développement n'est qu'une machine de test.

## 1. Capture + encodage vidéo → `MediaSource` — fait

`windows::WindowsCaptureSource`, branchée par défaut dans `kairosd` (sans `--dev-video`).

Chaîne, entièrement sur le GPU :
1. **Capture** (`capture.rs`) : Windows Graphics Capture de l'écran principal, pool « free
   threaded » de 2 textures BGRA. Le thread de la source vient chercher la dernière image à chaque
   tick ; pas de cadre jaune (Windows 11) ; changement de résolution géré.
2. **Conversion** (`convert.rs`) : `ID3D11VideoProcessor`, BGRA → NV12 BT.709 et réduction à
   `video.max_height`, dans un anneau de 8 textures.
3. **Encodage** (`encoder.rs`) : MFT H.264 Media Foundation. Ordre d'essai : encodeurs matériels du
   fabricant de la carte (NVENC, AMF ou Quick Sync), puis les autres encodeurs matériels, puis
   l'encodeur logiciel de Windows. Réglages : CBR, GOP de 2 s, 0 image B, faible latence. Les
   réglages refusés par un encodeur sont ignorés. SPS/PPS ajoutés aux images clés si l'encodeur ne
   les répète pas.
4. **Cadence** (`source.rs`) : un thread à fps constant ; horodatage = temps prévu du tick (flux
   parfaitement régulier) ; écran figé → la dernière image est renvoyée ; encodeur en retard →
   l'image est sautée, jamais attendue. Un second thread lit les événements de l'encodeur
   asynchrone. Chaîne cassée (pilote réinitialisé…) → reconstruite automatiquement.

Configuration (`kairos.toml`) :

```toml
[video]
fps = 60
max_height = 1080   # 0 = taille de l'écran
bitrate_kbps = 0    # 0 = automatique (≈ 0,1 bit/pixel : 12 Mbit/s en 1080p60)
```

Diagnostic : `KAIROS_ENCODER=software` force l'encodeur logiciel (test du repli).
Test sur la vraie machine : `cargo test -p kairos-infrastructure --test windows_capture -- --ignored`.

Reste à faire :
- capturer la **fenêtre du jeu** plutôt que l'écran principal (avec l'étape 6) ;
- repli logiciel : baisser automatiquement définition et fps (13 % du processeur en 1080p60) ;
- mode adaptatif : baisser le débit si l'encodeur prend du retard ;
- mesurer l'impact en jeu (1 % low avec et sans Kairos).

## 2. Audio par application → pistes AAC — fait

`windows/audio/`, lancé par `WindowsCaptureSource` sur son propre thread (`kairos-audio`).

- **Une piste par application suivie** (jeu, Discord, navigateur, configurables) + le micro.
  Capture « process loopback » (`ActivateAudioInterfaceAsync`) du processus racine et de ses
  enfants, retrouvé par son exécutable toutes les 2 s : application lancée, fermée ou relancée
  en cours de route sans intervention.
- **Windows plus ancien que le build 20348** (Windows 10 grand public) : la capture par
  application n'existe pas ; une seule piste « Son du PC » (loopback de la sortie par défaut).
- **Flux continu** : `audio::PcmTimeline` (testé sans Windows) place chaque paquet à son heure de
  capture (position QPC de WASAPI), comble par du silence ce qui n'arrive pas (application muette
  ou fermée), jette ce qui arrive trop tard, et absorbe 10 ms de gigue ou de dérive sans clic.
- Encodage AAC-LC par l'encodeur de Windows, 48 kHz stéréo, débit par piste 96/128/160/192 kbit/s.
- Micro **désactivé par défaut** (Windows afficherait en permanence qu'il est utilisé).

```toml
[audio]
enabled = true
microphone = false
bitrate_kbps = 160

[[audio.apps]]
name = "Jeu"
kind = "game"        # game, voice, browser, other
processes = ["VALORANT-Win64-Shipping.exe", "League of Legends.exe", "cs2.exe"]
# … puis Discord et Navigateur par défaut
```

Diagnostic : `KAIROS_AUDIO=system` force la piste « Son du PC ».

Reste à faire :
- la piste « Jeu » suivra le jeu détecté (étape 6) au lieu d'une liste d'exécutables ;
- encoder le silence coûte presque autant que du son (≈ 0,9 % d'un cœur par piste) : réutiliser
  une trame AAC de silence pré-encodée quand une piste est muette ;
- « Son du PC » : le son est en avance de 30 à 55 ms sur l'image (17 ms par application), à
  corriger si c'est gênant ;
- changement de sortie audio par défaut pendant la capture « Son du PC » non suivi.

## 3. Raccourci clavier → `Kairos::save_clip` — fait

`windows::HotkeyListener` : `RegisterHotKey` sur un thread à boucle de messages (pas de crochet
clavier bas niveau), `MOD_NOREPEAT` pour qu'une touche maintenue ne déclenche qu'une fois.
`kairosd` appelle `app.save_clip(None, ClipTrigger::Hotkey, None)` sur un thread de travail.

```toml
[hotkeys]
save_clip = "Alt+F8"   # "" = désactivé
```

- Par défaut `Alt+F8` : évite Alt+F10 (NVIDIA), Ctrl+Shift+S (AMD), F8 (Medal), Win+Alt+G (Xbox).
- Une lettre ou un chiffre seul est refusé : Windows garde la touche pour lui, elle n'arriverait
  plus au jeu ni au chat.
- Raccourci déjà pris par une autre application : avertissement, l'enregistrement continue.

Reste à faire : un retour visible ou sonore à l'appui (avec l'interface).

## 4. Touches pressées → `Kairos::record_inputs`

`RegisterRawInputDevices` (clavier + souris, `RIDEV_INPUTSINK`), lot envoyé toutes les ~250 ms.
Pas de hook bas niveau (`SetWindowsHookEx`) : plus risqué face aux anticheats.

## 5. Détection à l'image → `FrameAnalyzer`

- Le moteur générique `TemplateAnalyzer` est prêt et testé.
- Côté capture : 2 à 4 fois par seconde, copier **seulement** les zones demandées par
  `FrameAnalyzer::regions()`, converties en niveaux de gris et réduites sur le GPU, puis
  `analyze()` → `app.record_events(..)`.
- Modules de jeu : `games/<jeu>.toml` + modèles `.pgm` (voir `docs/games/valorant.example.toml`).
  Les modèles se créent à partir de captures d'écran réelles, par résolution et langue du jeu.

## 6. Détection du jeu lancé → sessions

Surveiller les processus (`valorant.exe`, `League of Legends.exe`, `cs2.exe`) toutes les 2 s :
`end_session()` puis `start_session(Some(game))` au changement, et choisir le module de vision.

## 7. API officielles (LoL, CS2)

Adaptateurs séparés qui appellent `record_events` :
- LoL : Live Client Data API (`https://127.0.0.1:2999/liveclientdata/eventdata`).
- CS2 : Game State Integration (fichier `gamestate_integration_kairos.cfg` + petit serveur HTTP local).
