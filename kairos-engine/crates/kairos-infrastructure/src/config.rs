//! Configuration utilisateur (fichier TOML), traduite en types du domaine.

use std::path::{Path, PathBuf};

use kairos_domain::{AudioSourceKind, AutoClipPolicy, DomainError, GameId, ReplayLimits, Span};
use serde::{Deserialize, Serialize};

use crate::hotkey::{Hotkey, HotkeyError};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("lecture de {path} impossible")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("écriture de {path} impossible")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("fichier de configuration invalide : {0}")]
    Parse(#[from] toml::de::Error),
    #[error("sérialisation impossible : {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error(transparent)]
    Invalid(#[from] DomainError),
    #[error("raccourci « {value} » invalide : {source}")]
    Hotkey { value: String, source: HotkeyError },
    #[error("{0}")]
    OutOfRange(String),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AppConfig {
    pub buffer: BufferConfig,
    pub clips: ClipsConfig,
    pub auto_clip: AutoClipConfig,
    pub video: VideoConfig,
    pub audio: AudioConfig,
    pub hotkeys: HotkeysConfig,
    pub matches: MatchesConfig,
    pub ipc: IpcConfig,
}

/// Parties enregistrées en entier, en plus de la mémoire tampon.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MatchesConfig {
    /// Identifiants des jeux dont chaque partie est enregistrée (ex. `"league_of_legends"`).
    pub record: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BufferConfig {
    /// Durée gardée en mémoire, en secondes.
    pub seconds: u64,
    /// Plafond mémoire du replay buffer, en Mo.
    pub max_memory_mb: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClipsConfig {
    pub directory: PathBuf,
    pub default_length_seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AutoClipConfig {
    pub enabled: bool,
    pub min_streak: u8,
    pub on_objectives: bool,
    pub pre_roll_seconds: u64,
    pub post_roll_seconds: u64,
    pub max_length_seconds: u64,
}

/// Réglages de capture vidéo. Valables pour toutes les cartes graphiques : l'encodeur matériel
/// disponible (NVIDIA, AMD ou Intel) est choisi au démarrage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VideoConfig {
    /// Images par seconde enregistrées.
    pub fps: u32,
    /// Hauteur maximale de la vidéo : l'écran est réduit au-delà (0 = taille de l'écran).
    pub max_height: u32,
    /// Débit en kbit/s (0 = choisi d'après la résolution et les fps).
    pub bitrate_kbps: u32,
}

/// Pistes audio. Chaque application listée a sa propre piste, pour pouvoir la couper à
/// l'export (Windows 11 ; avant, une seule piste « Son du PC »).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AudioConfig {
    pub enabled: bool,
    /// Piste du micro. Désactivée par défaut : Windows affiche alors en permanence qu'il est
    /// utilisé.
    pub microphone: bool,
    /// Débit par piste en kbit/s (96, 128, 160 ou 192).
    pub bitrate_kbps: u32,
    pub apps: Vec<AudioAppConfig>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioAppConfig {
    /// Nom de la piste, ex. « Discord ».
    pub name: String,
    /// Piste enregistrée (on la garde dans la liste pour pouvoir la réactiver).
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    pub kind: AudioKind,
    /// Exécutables suivis, par ordre de priorité.
    pub processes: Vec<String>,
}

fn enabled_by_default() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioKind {
    Game,
    Voice,
    Browser,
    Other,
}

impl From<AudioKind> for AudioSourceKind {
    fn from(kind: AudioKind) -> Self {
        match kind {
            AudioKind::Game => Self::Game,
            AudioKind::Voice => Self::Voice,
            AudioKind::Browser => Self::Browser,
            AudioKind::Other => Self::Other,
        }
    }
}

/// Raccourcis clavier globaux, ex. `"Alt+F8"`. Chaîne vide = désactivé.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HotkeysConfig {
    /// Garde les dernières secondes (durée : `clips.default_length_seconds`).
    pub save_clip: String,
}

impl Default for HotkeysConfig {
    fn default() -> Self {
        Self {
            save_clip: "Alt+F8".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct IpcConfig {
    /// Nom du canal : `\\.\pipe\<name>` sous Windows, `<dossier temp>/<name>.sock` ailleurs.
    pub name: String,
}

impl Default for BufferConfig {
    fn default() -> Self {
        Self {
            seconds: 120,
            max_memory_mb: 512,
        }
    }
}

impl Default for ClipsConfig {
    fn default() -> Self {
        Self {
            directory: default_clips_dir(),
            default_length_seconds: 30,
        }
    }
}

impl Default for AutoClipConfig {
    fn default() -> Self {
        let d = AutoClipPolicy::default();
        Self {
            enabled: d.enabled,
            min_streak: d.min_streak,
            on_objectives: d.on_objectives,
            pre_roll_seconds: d.pre_roll.as_micros() / 1_000_000,
            post_roll_seconds: d.post_roll.as_micros() / 1_000_000,
            max_length_seconds: d.max_length.as_micros() / 1_000_000,
        }
    }
}

impl Default for VideoConfig {
    fn default() -> Self {
        Self {
            fps: 60,
            max_height: 1080,
            bitrate_kbps: 0,
        }
    }
}

impl Default for AudioConfig {
    fn default() -> Self {
        let app = |name: &str, kind, processes: &[&str]| AudioAppConfig {
            name: name.into(),
            enabled: true,
            kind,
            processes: processes.iter().map(|p| (*p).to_owned()).collect(),
        };
        Self {
            enabled: true,
            microphone: false,
            bitrate_kbps: 160,
            apps: vec![
                app(
                    "Jeu",
                    AudioKind::Game,
                    &[
                        "VALORANT-Win64-Shipping.exe",
                        "League of Legends.exe",
                        "cs2.exe",
                    ],
                ),
                app(
                    "Discord",
                    AudioKind::Voice,
                    &["Discord.exe", "DiscordPTB.exe", "DiscordCanary.exe"],
                ),
                app(
                    "Navigateur",
                    AudioKind::Browser,
                    &[
                        "chrome.exe",
                        "msedge.exe",
                        "firefox.exe",
                        "brave.exe",
                        "opera.exe",
                    ],
                ),
            ],
        }
    }
}

impl Default for IpcConfig {
    fn default() -> Self {
        Self {
            name: "kairos".into(),
        }
    }
}

fn default_clips_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    home.join("Videos").join("Kairos")
}

impl AppConfig {
    /// Lit le fichier, ou renvoie la configuration par défaut s'il n'existe pas.
    ///
    /// # Errors
    /// Fichier illisible ou invalide.
    pub fn load_or_default(path: &Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(toml::from_str(&text)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(ConfigError::Read {
                path: path.to_path_buf(),
                source,
            }),
        }
    }

    /// # Errors
    /// Écriture impossible.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let text = toml::to_string_pretty(self)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|source| ConfigError::Write {
                path: path.to_path_buf(),
                source,
            })?;
        }
        std::fs::write(path, text).map_err(|source| ConfigError::Write {
            path: path.to_path_buf(),
            source,
        })
    }

    /// # Errors
    /// Valeurs incohérentes (fenêtre nulle…).
    pub fn replay_limits(&self) -> Result<ReplayLimits, ConfigError> {
        let bytes = usize::try_from(self.buffer.max_memory_mb.saturating_mul(1024 * 1024))
            .unwrap_or(usize::MAX);
        Ok(ReplayLimits::new(
            Span::from_secs(self.buffer.seconds),
            bytes,
        )?)
    }

    /// Vérifie toutes les valeurs, pour refuser un réglage avant de l'enregistrer.
    ///
    /// # Errors
    /// La première valeur hors limites, avec un message lisible.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let range = |ok: bool, message: &str| {
            if ok {
                Ok(())
            } else {
                Err(ConfigError::OutOfRange(message.to_owned()))
            }
        };
        range(
            (10..=1800).contains(&self.buffer.seconds),
            "la durée gardée en mémoire va de 10 s à 30 min",
        )?;
        range(
            (64..=16_384).contains(&self.buffer.max_memory_mb),
            "la mémoire du buffer va de 64 Mo à 16 Go",
        )?;
        range(
            !self.clips.directory.as_os_str().is_empty(),
            "le dossier des clips est vide",
        )?;
        range(
            (5..=1800).contains(&self.clips.default_length_seconds),
            "la durée d'un clip va de 5 s à 30 min",
        )?;
        range(
            (1..=240).contains(&self.video.fps),
            "les images par seconde vont de 1 à 240",
        )?;
        range(
            self.video.max_height == 0 || (240..=4320).contains(&self.video.max_height),
            "la hauteur de la vidéo va de 240 à 4320 pixels (0 = celle de l'écran)",
        )?;
        range(
            self.video.bitrate_kbps == 0 || (500..=200_000).contains(&self.video.bitrate_kbps),
            "le débit vidéo va de 0,5 à 200 Mbit/s (0 = automatique)",
        )?;
        range(
            (64..=320).contains(&self.audio.bitrate_kbps),
            "le débit audio va de 64 à 320 kbit/s",
        )?;
        range(
            self.audio
                .apps
                .iter()
                .all(|a| !a.name.trim().is_empty() && !a.processes.is_empty()),
            "chaque piste audio a besoin d'un nom et d'au moins un programme",
        )?;
        range(
            (1..=10).contains(&self.auto_clip.min_streak),
            "le seuil d'auto-clip va de 1 à 10 kills",
        )?;
        range(
            !self.ipc.name.trim().is_empty(),
            "le nom du canal IPC est vide",
        )?;
        self.replay_limits()?;
        self.save_clip_hotkey()?;
        Ok(())
    }

    /// Jeux dont chaque partie est enregistrée en entier.
    #[must_use]
    pub fn match_games(&self) -> Vec<GameId> {
        self.matches
            .record
            .iter()
            .filter(|id| !id.trim().is_empty())
            .map(|id| GameId::new(id))
            .collect()
    }

    #[must_use]
    pub fn auto_clip_policy(&self) -> AutoClipPolicy {
        let a = &self.auto_clip;
        AutoClipPolicy {
            enabled: a.enabled,
            min_streak: a.min_streak.max(1),
            on_objectives: a.on_objectives,
            pre_roll: Span::from_secs(a.pre_roll_seconds),
            post_roll: Span::from_secs(a.post_roll_seconds),
            max_length: Span::from_secs(a.max_length_seconds.max(5)),
        }
    }

    /// Raccourci de sauvegarde, `None` s'il est désactivé.
    ///
    /// # Errors
    /// Raccourci mal écrit.
    pub fn save_clip_hotkey(&self) -> Result<Option<Hotkey>, ConfigError> {
        let value = self.hotkeys.save_clip.trim();
        if value.is_empty() {
            return Ok(None);
        }
        value
            .parse()
            .map(Some)
            .map_err(|source| ConfigError::Hotkey {
                value: value.to_owned(),
                source,
            })
    }

    #[must_use]
    pub fn default_clip_length(&self) -> Span {
        Span::from_secs(
            self.clips
                .default_length_seconds
                .clamp(5, self.buffer.seconds.max(5)),
        )
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn partial_file_keeps_defaults() {
        let cfg: AppConfig = toml::from_str("[buffer]\nseconds = 60\n").unwrap();
        assert_eq!(cfg.buffer.seconds, 60);
        assert_eq!(cfg.buffer.max_memory_mb, 512);
        assert_eq!(cfg.auto_clip.min_streak, 3);
    }

    #[test]
    fn audio_apps_are_configurable() {
        let cfg: AppConfig = toml::from_str(
            "[audio]
microphone = true
[[audio.apps]]
name = \"Jeu\"
kind = \"game\"
processes = [\"game.exe\"]
",
        )
        .unwrap();
        assert!(cfg.audio.enabled && cfg.audio.microphone);
        assert_eq!(cfg.audio.apps.len(), 1);
        assert_eq!(
            AudioSourceKind::from(cfg.audio.apps[0].kind),
            AudioSourceKind::Game
        );
        assert_eq!(AppConfig::default().audio.apps.len(), 3);
    }

    #[test]
    fn hotkey_defaults_and_can_be_disabled() {
        let cfg = AppConfig::default();
        assert_eq!(
            cfg.save_clip_hotkey().unwrap().unwrap().to_string(),
            "Alt+F8"
        );
        let off: AppConfig = toml::from_str(
            "[hotkeys]
save_clip = \"\"
",
        )
        .unwrap();
        assert_eq!(off.save_clip_hotkey().unwrap(), None);
        let bad: AppConfig = toml::from_str(
            "[hotkeys]
save_clip = \"K\"
",
        )
        .unwrap();
        assert!(bad.save_clip_hotkey().is_err());
    }

    #[test]
    fn unknown_keys_are_rejected() {
        assert!(toml::from_str::<AppConfig>("[buffer]\nsecondes = 60\n").is_err());
    }

    #[test]
    fn roundtrip_through_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kairos.toml");
        let cfg = AppConfig::default();
        cfg.save(&path).unwrap();
        assert_eq!(AppConfig::load_or_default(&path).unwrap(), cfg);
    }

    #[test]
    fn zero_window_is_invalid() {
        let mut cfg = AppConfig::default();
        cfg.buffer.seconds = 0;
        assert!(cfg.replay_limits().is_err());
    }

    #[test]
    fn validation_accepts_defaults_and_refuses_nonsense() {
        assert!(AppConfig::default().validate().is_ok());
        let mut cfg = AppConfig::default();
        cfg.video.fps = 0;
        assert!(cfg.validate().is_err());
        let mut cfg = AppConfig::default();
        cfg.hotkeys.save_clip = "K".into();
        assert!(cfg.validate().is_err());
        let mut cfg = AppConfig::default();
        cfg.audio.apps[0].processes.clear();
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn audio_apps_without_enabled_flag_stay_enabled() {
        let cfg: AppConfig = toml::from_str(
            "[[audio.apps]]
name = \"Jeu\"
kind = \"game\"
processes = [\"game.exe\"]
",
        )
        .unwrap();
        assert!(cfg.audio.apps[0].enabled);
    }
}
