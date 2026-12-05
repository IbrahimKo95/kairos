# Kairos — moteur d'enregistrement

Moteur en Rust de Kairos, le logiciel de clips de jeu léger. Il tourne en arrière-plan, garde les
dernières minutes de jeu **déjà encodées** en mémoire et écrit un clip MP4 **sans réencodage** quand
on le lui demande (raccourci, détection automatique, interface).

## Architecture

Clean Architecture découpée en crates : le compilateur interdit qu'une couche intérieure dépende
d'une couche extérieure.

```
                 ┌─────────────────────────────────────────────┐
                 │ kairosd  (racine de composition, binaire)   │
                 └──────┬──────────────────────┬───────────────┘
                        │                      │
        ┌───────────────▼──────────┐   ┌───────▼───────────────────┐
        │ kairos-infrastructure    │   │ kairos-ipc                │
        │ SQLite, MP4, fichiers,   │   │ protocole JSON local      │
        │ config, vision, sources  │   │ (named pipe / socket)     │
        └───────────────┬──────────┘   └───────┬───────────────────┘
                        │   implémentent les ports / appellent les cas d'usage
                 ┌──────▼──────────────────────▼──────┐
                 │ kairos-application                 │
                 │ cas d'usage + ports (traits)       │
                 └──────────────────┬─────────────────┘
                                    │
                 ┌──────────────────▼─────────────────┐
                 │ kairos-domain                      │
                 │ entités + règles métier, zéro I/O  │
                 └────────────────────────────────────┘
```

| Crate | Rôle | Dépend de |
|---|---|---|
| `kairos-domain` | Replay buffer, clips, sessions, événements, règles d'auto-clip et de titre | `thiserror` uniquement |
| `kairos-application` | Cas d'usage (`SaveClip`, `RecordGameEvents`, `FireDueAutoClip`…) et **ports** | domaine |
| `kairos-infrastructure` | Adaptateurs : `SqliteStore`, `Mp4ClipMuxer`, `FsClipStorage`, `SystemClock`, `TemplateAnalyzer`, `FileReplaySource` | application, domaine |
| `kairos-ipc` | Adaptateur de présentation : DTO, serveur local, notifications | application, domaine |
| `kairosd` | Assemble tout, gère le cycle de vie | tout |

### Règles suivies

- **Règle de dépendance** : les dépendances pointent vers le domaine, vérifiable avec `cargo tree -p kairos-domain`.
- **Ports et adaptateurs** : l'application ne connaît que des traits (`ClipMuxer`, `ClipRepository`, `MediaSource`…). Changer SQLite ou le format de fichier ne touche aucun cas d'usage.
- **Un cas d'usage = une structure**, dépendances injectées à la construction ; la façade `Kairos` ne fait qu'assembler.
- **DTO aux frontières** : le domaine ne dépend pas de `serde` ; l'IPC traduit.
- **Erreurs typées par couche** (`DomainError`, `PortError`, `AppError`, `IpcError`), `anyhow` seulement dans le binaire.
- `unsafe` interdit partout (`#![forbid(unsafe_code)]`), sauf dans le module `windows` de l'infrastructure, pour les appels COM ; chaque bloc y est justifié par un commentaire `SAFETY`.
- Clippy sans avertissement, `unwrap` signalé hors tests.

### Ce qui garde le moteur léger

- Le buffer ne stocke que des paquets compressés, partagés par `Arc` : garder un clip ne copie jamais la vidéo.
- Le verrou du buffer n'est tenu que le temps de copier des pointeurs ; l'écriture MP4 se fait ensuite, hors du chemin de l'encodeur.
- Éviction par GOP entier : un clip commence toujours sur une image clé, donc aucun réencodage n'est nécessaire.
- Pistes audio séparées par application : couper Discord à l'export ne demande aucun recalcul.
- Runtime réduit (2 threads de travail). Mesuré en release, flux 1080p60 à 12 Mbit/s + audio : **0,45 % d'un cœur**, binaire de **5,9 Mo**.
- Mémoire du buffer ≈ débit × durée (ex. 12 Mbit/s × 120 s ≈ 180 Mo), plafonnée par `buffer.max_memory_mb`.

## Lancer

```bash
cargo test                       # 88 tests (dont deux bout en bout si ffmpeg est installé)
cargo test -p kairos-infrastructure --test windows_capture -- --ignored   # vraie capture (Windows)
cargo run --release -p kairosd -- --game valorant                        # capture l'écran principal
```

Sous Windows, `kairosd` capture l'écran principal et l'encode avec la carte graphique, quel que
soit son fabricant, avec une piste audio par application (jeu, Discord, navigateur) et le micro en
option (sections `[video]` et `[audio]` de `kairos.toml`). **Alt+F8** garde les 30 dernières
secondes (section `[hotkeys]`). Mesuré sur la machine de test, 1080p60
en matériel + 4 pistes audio : **≈ 1,6 % du processeur**.

Sans capture Windows (autre OS, ou pour des tests reproductibles), on peut faire tourner tout le
moteur sur un flux de test :

```bash
ffmpeg -f lavfi -i testsrc2=size=1920x1080:rate=60 -t 30 -c:v libx264 -g 120 -bf 0 \
       -x264-params aud=1 -f h264 test.h264
ffmpeg -f lavfi -i sine=sample_rate=48000 -ac 2 -t 30 -c:a aac -f adts test.aac
cargo run --release -p kairosd -- --dev-video test.h264 --dev-audio test.aac \
       --dev-size 1920x1080 --dev-fps 60 --game valorant
```

Données : `%APPDATA%\Kairos` (base `kairos.db`, `kairos.toml`). Clips : `Vidéos\Kairos\<jeu>\<date>\`.

## Protocole IPC (v1)

Une ligne JSON par message sur `\\.\pipe\kairos` (Windows) ou `$TMPDIR/kairos.sock`.

```json
→ {"id":1,"method":"clip.save","params":{"seconds":30}}
← {"id":1,"ok":{"id":4,"title":"Quadra kill","path":"...","duration_ms":31000,...}}
← {"event":"clip_saved","data":{...}}            (diffusé à tous les clients)
← {"id":2,"error":{"code":"no_active_session","message":"aucune session en cours"}}
```

| Méthode | Paramètres |
|---|---|
| `hello`, `status` | — (`hello` donne aussi le `pid` du moteur ; `status.match_recording` : partie enregistrée en entier) |
| `session.start` / `session.end` | `{game?}` / — |
| `sessions.recent` | `{limit?}` |
| `games.list` | — → jeux reconnus sur ce PC : `{id, name, icon (PNG en data URL), last_seen_unix_ms}` |
| `clip.save` | `{seconds?, title?}` |
| `clips.list` | `{game?, session?, limit?}` |
| `clip.rename` / `clip.delete` | `{id, title}` / `{id}` |
| `clip.timeline` | `{id}` → événements et touches positionnés en ms |
| `events.record` | `{events:[{kind, streak?, name?, won?}]}` |
| `autoclip.get` / `autoclip.set` | — / réglages complets (en mémoire seulement) |
| `config.get` / `config.set` | — / `{ config }` : tout `kairos.toml`, validé puis écrit ; renvoie `{ config, path, restart_required }` |
| `engine.shutdown` | — : répond `{stopping: true}`, puis arrêt propre (capture coupée, session close) |

Codes d'erreur : `no_active_session`, `session_already_active`, `not_recording`, `buffer_empty`,
`clip_not_found`, `invalid`, `invalid_request`, `internal`.

## État d'avancement

Fait et testé : domaine, cas d'usage, SQLite, écriture MP4 H.264 + AAC multipiste (vérifiée par
ffprobe et décodage complet), rangement des clips, configuration, détection à l'image (moteur
générique), IPC, démon, auto-clip de bout en bout, capture et encodage vidéo Windows (tout
fabricant de carte, repli logiciel), audio séparé par application, raccourci clavier,
reconnaissance de tous les jeux, parties enregistrées en entier pour les jeux choisis
(`[matches] record = ["league_of_legends"]` dans `kairos.toml`, appliqué tout de suite).

À faire sur Windows : voir [`docs/WINDOWS.md`](docs/WINDOWS.md). Suivi détaillé : [`docs/JOURNAL.md`](docs/JOURNAL.md).
