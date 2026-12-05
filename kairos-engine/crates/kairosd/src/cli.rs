//! Arguments de ligne de commande (volontairement sans dépendance).

use std::path::PathBuf;

use anyhow::{bail, Context, Result};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Args {
    pub config: Option<PathBuf>,
    pub data_dir: Option<PathBuf>,
    pub clips_dir: Option<PathBuf>,
    pub ipc_name: Option<String>,
    pub game: Option<String>,
    pub dev_video: Option<PathBuf>,
    pub dev_audio: Option<PathBuf>,
    pub dev_size: (u32, u32),
    pub dev_fps: u32,
}

pub const HELP: &str = "kairosd — moteur d'enregistrement de Kairos

USAGE : kairosd [OPTIONS]

  --config <fichier>      Fichier de configuration (défaut : <données>/kairos.toml)
  --data-dir <dossier>    Dossier des données (base, configuration)
  --clips-dir <dossier>   Dossier des clips (remplace la configuration)
  --ipc-name <nom>        Nom du canal IPC (défaut : kairos)
  --game <id>             Jeu de la première session (ex. valorant)

Mode développement (sans capture Windows) :
  --dev-video <h264>      Rejoue un flux H.264 Annex B avec AUD
  --dev-audio <aac>       Rejoue un flux AAC ADTS
  --dev-size <LxH>        Résolution du flux (défaut : 1280x720)
  --dev-fps <n>           Images par seconde du flux (défaut : 30)
";

impl Args {
    /// # Errors
    /// Option inconnue ou valeur manquante.
    pub fn parse(mut it: impl Iterator<Item = String>) -> Result<Option<Self>> {
        let mut a = Self {
            dev_size: (1280, 720),
            dev_fps: 30,
            ..Self::default()
        };
        while let Some(flag) = it.next() {
            let mut value = || {
                it.next()
                    .with_context(|| format!("valeur manquante après {flag}"))
            };
            match flag.as_str() {
                "-h" | "--help" => return Ok(None),
                "--config" => a.config = Some(value()?.into()),
                "--data-dir" => a.data_dir = Some(value()?.into()),
                "--clips-dir" => a.clips_dir = Some(value()?.into()),
                "--ipc-name" => a.ipc_name = Some(value()?),
                "--game" => a.game = Some(value()?),
                "--dev-video" => a.dev_video = Some(value()?.into()),
                "--dev-audio" => a.dev_audio = Some(value()?.into()),
                "--dev-fps" => a.dev_fps = value()?.parse().context("--dev-fps")?,
                "--dev-size" => {
                    let v = value()?;
                    let (w, h) = v
                        .split_once('x')
                        .context("--dev-size attend LxH, ex. 1280x720")?;
                    a.dev_size = (w.parse().context("largeur")?, h.parse().context("hauteur")?);
                }
                other => bail!("option inconnue : {other} (voir --help)"),
            }
        }
        Ok(Some(a))
    }
}

/// `%APPDATA%\Kairos` sous Windows, `$XDG_DATA_HOME/kairos` ou `~/.local/share/kairos` ailleurs.
#[must_use]
pub fn default_data_dir() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("Kairos");
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(xdg).join("kairos");
    }
    std::env::var_os("HOME").map_or_else(
        || PathBuf::from(".kairos"),
        |h| PathBuf::from(h).join(".local/share/kairos"),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Result<Option<Args>> {
        Args::parse(s.split_whitespace().map(String::from))
    }

    #[test]
    fn parses_dev_options() {
        let a = parse("--dev-video a.h264 --dev-size 640x360 --dev-fps 60 --game valorant")
            .unwrap()
            .unwrap();
        assert_eq!(a.dev_size, (640, 360));
        assert_eq!(a.dev_fps, 60);
        assert_eq!(a.game.as_deref(), Some("valorant"));
    }

    #[test]
    fn rejects_unknown_flags_and_missing_values() {
        assert!(parse("--nope").is_err());
        assert!(parse("--config").is_err());
        assert!(parse("--help").unwrap().is_none());
    }
}
