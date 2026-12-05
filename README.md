<div align="center">

<img src="kairos-ui/src-tauri/icons/logo.svg" width="96" alt="Logo Kairos">

# Kairos

**Enregistre tes meilleurs moments de jeu, sans perdre une seule image par seconde.**

Kairos tourne en fond pendant que tu joues, garde les dernières minutes en mémoire et en fait un
clip au moment où tu le demandes, ou tout seul quand il se passe quelque chose.

[![Release](https://img.shields.io/github/v/release/IbrahimKo95/kairos?label=version&color=ff8a4c)](https://github.com/IbrahimKo95/kairos/releases/latest)
[![Build](https://img.shields.io/github/actions/workflow/status/IbrahimKo95/kairos/release.yml?branch=main&label=build)](https://github.com/IbrahimKo95/kairos/actions/workflows/release.yml)
![Windows 10/11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078d4)
![Rust](https://img.shields.io/badge/moteur-Rust-dea584)
![Tauri](https://img.shields.io/badge/interface-Tauri%202%20%2B%20React-24c8db)

[**Télécharger pour Windows**](https://github.com/IbrahimKo95/kairos/releases/latest) ·
[Fonctionnalités](#fonctionnalités) · [Architecture](#architecture) · [Développer](#développer)

<br>

<img src="docs/images/clips.png" alt="Bibliothèque de clips de Kairos" width="900">

</div>

---

## Pourquoi Kairos

Les enregistreurs de clips habituels sont lourds : une interface web toujours ouverte, de la
publicité, un overlay injecté dans le jeu, et des FPS en moins. Kairos part de l'idée inverse :
**aucun coût en jeu**.

- La vidéo est encodée **par la carte graphique** (NVIDIA NVENC, AMD AMF, Intel Quick Sync), avec
  un repli logiciel si aucune n'est disponible. Kairos fonctionne sur n'importe quel PC Windows.
- Le moteur garde des paquets **déjà compressés** : garder un clip ne réencode rien, il recopie.
- Rien n'est injecté dans le jeu : l'écran est capturé par Windows (Graphics Capture), sans overlay
  ni hook.
- Mesuré sur la machine de test en 1080p60 avec quatre pistes audio : **≈ 1,6 % du processeur**,
  pour un moteur de **≈ 5 Mo**.

## Fonctionnalités

| | |
|---|---|
| **Replay instantané** | `Alt+F8` garde les 30 dernières secondes (durée et raccourci réglables). |
| **Clips automatiques** | À partir des événements de partie (série d'éliminations, manche gagnée…), le moteur coupe le clip tout seul et le titre (« Quadra kill »). La détection à l'image se règle par jeu ; les intégrations des jeux sont en cours. |
| **Parties complètes** | Pour les jeux choisis (League of Legends, par exemple), chaque partie est enregistrée du début à la fin. |
| **Audio séparé** | Une piste par application : jeu, Discord, navigateur, micro. Coupe Discord à l'export sans rien recalculer. |
| **Jeux reconnus** | Tous les jeux installés sont détectés, avec leur icône. La session démarre et s'arrête toute seule. |
| **Bibliothèque** | Clips rangés par jeu et par session, lecteur intégré, renommage, export, suppression. |
| **Discret** | Lancement avec Windows, fenêtre cachée près de l'horloge, le moteur continue d'enregistrer. |

<table>
  <tr>
    <td><img src="docs/images/player.png" alt="Lecteur de clip"></td>
    <td><img src="docs/images/games.png" alt="Jeux reconnus"></td>
  </tr>
  <tr>
    <td align="center"><sub>Lecteur, avec les moments clés sur la frise</sub></td>
    <td align="center"><sub>Jeux reconnus, réglage par jeu</sub></td>
  </tr>
  <tr>
    <td><img src="docs/images/sessions.png" alt="Sessions de jeu"></td>
    <td><img src="docs/images/settings.png" alt="Réglages"></td>
  </tr>
  <tr>
    <td align="center"><sub>Sessions de jeu</sub></td>
    <td align="center"><sub>Réglages : lancement avec Windows, zone de notification</sub></td>
  </tr>
</table>

## Installer

1. Télécharge `Kairos_<version>_x64-setup.exe` depuis la
   [dernière release](https://github.com/IbrahimKo95/kairos/releases/latest).
2. Lance-le. L'installation se fait pour ton utilisateur, sans droits administrateur.
3. La présentation du premier lancement règle l'essentiel : qualité, audio, raccourci, lancement
   avec Windows.

<p align="center"><img src="docs/images/onboarding.png" alt="Présentation du premier lancement" width="720"></p>

Pour mettre à jour, lance simplement le nouvel installeur : il ferme Kairos proprement (la partie
en cours est finalisée) puis remplace les fichiers. Tes clips et réglages sont conservés.

> [!NOTE]
> L'installeur n'est pas encore signé : Windows SmartScreen peut afficher un avertissement.
> Clique sur « Informations complémentaires » puis « Exécuter quand même ».

**Où sont mes fichiers ?** Clips dans `Vidéos\Kairos\<jeu>\<date>\`, réglages et base de données
dans `%APPDATA%\Kairos`.

## Architecture

Kairos est fait de deux programmes qui se parlent par un canal local :

```mermaid
flowchart LR
    subgraph UI["kairos-ui · Tauri 2 + React"]
        R["Écrans React"] <--> T["Pont Rust"]
    end
    subgraph ENGINE["kairosd · Rust"]
        C["Capture écran + audio"] --> E["Encodeur GPU"]
        E --> B[("Replay buffer : paquets compressés")]
        B --> M["Écriture MP4 sans réencodage"]
        M --> S[("SQLite : clips, sessions")]
    end
    T <-->|"JSON sur un named pipe local"| ENGINE
```

- **[`kairos-engine/`](kairos-engine)** : le moteur `kairosd`, en Rust, découpé en
  Clean Architecture (domaine, cas d'usage, infrastructure, IPC). Il capture, encode, garde le
  buffer, écrit les clips et les range. Il tourne sans fenêtre et survit à la fermeture de
  l'interface. Détails dans [son README](kairos-engine/README.md).
- **[`kairos-ui/`](kairos-ui)** : l'application de bureau, en Tauri 2 + React + TypeScript. Elle
  n'enregistre rien elle-même : elle affiche et pilote le moteur, le lance s'il ne tourne pas, et
  se reconnecte s'il redémarre. Détails dans [son README](kairos-ui/README.md).

```
kairos-engine/
  crates/kairos-domain/          entités et règles métier, zéro I/O
  crates/kairos-application/     cas d'usage et ports (traits)
  crates/kairos-infrastructure/  capture Windows, encodeurs, MP4, SQLite, détection des jeux
  crates/kairos-ipc/             protocole JSON local
  crates/kairosd/                binaire, assemble le tout
kairos-ui/
  src/                           écrans React, client typé du protocole
  src-tauri/                     pont IPC, moteur embarqué, zone de notification, installeur
```

## Développer

**Prérequis** : Windows 10/11, [Rust](https://rustup.rs) 1.89 ou plus récent,
[Node.js](https://nodejs.org) 22 ou plus récent. `ffmpeg` est facultatif : il active les tests de
bout en bout.

```powershell
git clone https://github.com/IbrahimKo95/kairos.git
cd kairos/kairos-ui
npm install
npm run tauri dev
```

`npm run tauri dev` compile d'abord le moteur en release, l'embarque, puis ouvre l'application en
mode développement.

**Tests et vérifications** (les mêmes que la CI) :

```powershell
cd kairos-engine
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

**Installeur local** :

```powershell
cd kairos-ui
npm run tauri build
```

L'installeur sort dans `kairos-ui/src-tauri/target/release/bundle/nsis/`.

## Workflow Git

`main` est toujours publiable : chaque merge dessus produit un installeur.

1. Crée une branche par fonctionnalité ou correction : `git switch -c feature/ma-fonction`.
2. Pousse-la et ouvre une pull request vers `main`. La CI vérifie le moteur (formatage, clippy,
   tests) et l'interface (typage, compilation).
3. Monte la version si la fonctionnalité doit sortir : champ `version` de
   `kairos-ui/src-tauri/tauri.conf.json`, à reporter dans `kairos-ui/package.json`,
   `kairos-ui/src-tauri/Cargo.toml` et `kairos-engine/Cargo.toml`.
4. Merge. Le workflow **Release** construit l'installeur et publie la release `v<version>`.
   Si la version existe déjà, l'installeur reste téléchargeable dans les artefacts du run.

| Workflow | Quand | Ce qu'il fait |
|---|---|---|
| [`ci.yml`](.github/workflows/ci.yml) | Push sur une branche, pull request vers `main` | Formatage, clippy et tests du moteur ; typage et compilation de l'interface |
| [`release.yml`](.github/workflows/release.yml) | Merge sur `main` | Tests, installeur NSIS, release GitHub |

## Licence

Code source visible, **tous droits réservés**. Aucune licence de réutilisation n'est accordée pour
l'instant.
