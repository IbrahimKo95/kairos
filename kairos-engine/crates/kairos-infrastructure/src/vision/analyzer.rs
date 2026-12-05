//! Module de jeu générique piloté par un fichier TOML.
//!
//! Exemple (`games/valorant.toml`) :
//! ```toml
//! game = "valorant"
//!
//! [[regions]]
//! name = "kill_banner"
//! rect = [0.42, 0.72, 0.16, 0.12]   # x, y, largeur, hauteur (fractions de l'écran)
//!
//! [[detectors]]
//! region = "kill_banner"
//! template = "valorant/kill_banner.pgm"
//! threshold = 0.82
//! emits = "kill"
//! ```
//!
//! Un détecteur n'émet qu'au **front montant** (passage sous → au-dessus du seuil), avec une
//! hystérésis : le bandeau de kill reste affiché ~1,5 s mais ne compte qu'une fois.

use std::collections::HashMap;
use std::path::Path;

use kairos_application::ports::{FrameAnalyzer, RegionFrame};
use kairos_domain::{GameEventKind, GameId};
use serde::Deserialize;
use thiserror::Error;

use super::template::{GrayImage, TemplateMatcher};

/// Écart sous le seuil nécessaire pour « réarmer » un détecteur.
const HYSTERESIS: f32 = 0.10;

#[derive(Debug, Error)]
pub enum VisionError {
    #[error("module de jeu illisible : {0}")]
    Read(#[from] std::io::Error),
    #[error("module de jeu invalide : {0}")]
    Parse(#[from] toml::de::Error),
    #[error("modèle {path} invalide : {reason}")]
    Template { path: String, reason: String },
    #[error("le détecteur vise une zone inconnue : {0}")]
    UnknownRegion(String),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameModuleSpec {
    pub game: String,
    pub regions: Vec<RegionSpec>,
    pub detectors: Vec<DetectorSpec>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionSpec {
    pub name: String,
    pub rect: [f32; 4],
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetectorSpec {
    pub region: String,
    /// Chemin du modèle PGM, relatif au fichier du module.
    pub template: String,
    pub threshold: f32,
    pub emits: Emits,
}

/// Ce qu'émet un détecteur. `objective:<nom>` est accepté en TOML.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub enum Emits {
    Kill,
    Death,
    Assist,
    RoundWon,
    RoundLost,
    MatchWon,
    MatchLost,
    Objective(String),
}

impl TryFrom<String> for Emits {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        Ok(match s.as_str() {
            "kill" => Self::Kill,
            "death" => Self::Death,
            "assist" => Self::Assist,
            "round_won" => Self::RoundWon,
            "round_lost" => Self::RoundLost,
            "match_won" => Self::MatchWon,
            "match_lost" => Self::MatchLost,
            other => match other.strip_prefix("objective:") {
                Some(name) if !name.is_empty() => Self::Objective(name.to_string()),
                _ => return Err(format!("valeur `emits` inconnue : {other}")),
            },
        })
    }
}

#[derive(Debug)]
struct Detector {
    region: String,
    matcher: TemplateMatcher,
    threshold: f32,
    emits: Emits,
    armed: bool,
}

/// Adaptateur `FrameAnalyzer` : modèles d'image + suivi des séries de kills.
#[derive(Debug)]
pub struct TemplateAnalyzer {
    game: GameId,
    regions: Vec<(String, [f32; 4])>,
    detectors: Vec<Detector>,
    streak: u8,
}

impl TemplateAnalyzer {
    /// Charge un module depuis son fichier TOML et ses modèles PGM.
    ///
    /// # Errors
    /// Fichier ou modèle illisible, zone inconnue.
    pub fn load(spec_path: &Path) -> Result<Self, VisionError> {
        let spec: GameModuleSpec = toml::from_str(&std::fs::read_to_string(spec_path)?)?;
        let base = spec_path.parent().unwrap_or_else(|| Path::new("."));
        let mut templates = HashMap::new();
        for d in &spec.detectors {
            let path = base.join(&d.template);
            let bytes = std::fs::read(&path)?;
            let img = GrayImage::from_pgm(&bytes).map_err(|reason| VisionError::Template {
                path: path.display().to_string(),
                reason,
            })?;
            templates.insert(d.template.clone(), img);
        }
        Self::from_spec(spec, &templates)
    }

    /// # Errors
    /// Zone inconnue ou modèle manquant.
    pub fn from_spec(
        spec: GameModuleSpec,
        templates: &HashMap<String, GrayImage>,
    ) -> Result<Self, VisionError> {
        let detectors =
            spec.detectors
                .into_iter()
                .map(|d| {
                    if !spec.regions.iter().any(|r| r.name == d.region) {
                        return Err(VisionError::UnknownRegion(d.region));
                    }
                    let img = templates.get(&d.template).cloned().ok_or_else(|| {
                        VisionError::Template {
                            path: d.template.clone(),
                            reason: "modèle non chargé".into(),
                        }
                    })?;
                    Ok(Detector {
                        region: d.region,
                        matcher: TemplateMatcher::new(img),
                        threshold: d.threshold,
                        emits: d.emits,
                        armed: true,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            game: GameId::new(&spec.game),
            regions: spec.regions.into_iter().map(|r| (r.name, r.rect)).collect(),
            detectors,
            streak: 0,
        })
    }

    fn register(&mut self, emits: &Emits) -> GameEventKind {
        match emits {
            Emits::Kill => {
                self.streak = self.streak.saturating_add(1);
                GameEventKind::Kill {
                    streak: self.streak,
                }
            }
            Emits::Death => {
                self.streak = 0;
                GameEventKind::Death
            }
            Emits::Assist => GameEventKind::Assist,
            Emits::RoundWon | Emits::RoundLost => {
                self.streak = 0;
                GameEventKind::RoundEnd {
                    won: *emits == Emits::RoundWon,
                }
            }
            Emits::MatchWon | Emits::MatchLost => {
                self.streak = 0;
                GameEventKind::MatchEnd {
                    won: *emits == Emits::MatchWon,
                }
            }
            Emits::Objective(name) => GameEventKind::Objective(name.clone()),
        }
    }
}

impl FrameAnalyzer for TemplateAnalyzer {
    fn game(&self) -> GameId {
        self.game.clone()
    }

    fn regions(&self) -> Vec<(String, [f32; 4])> {
        self.regions.clone()
    }

    fn analyze(&mut self, frame: &RegionFrame) -> Vec<GameEventKind> {
        let image = GrayImage {
            width: frame.width,
            height: frame.height,
            pixels: frame.luma.clone(),
        };
        let mut fired = Vec::new();
        for (i, d) in self.detectors.iter_mut().enumerate() {
            if d.region != frame.region {
                continue;
            }
            let score = d.matcher.best_score(&image);
            if d.armed && score >= d.threshold {
                d.armed = false;
                fired.push(i);
            } else if !d.armed && score < d.threshold - HYSTERESIS {
                d.armed = true;
            }
        }
        fired
            .into_iter()
            .map(|i| {
                let emits = self.detectors[i].emits.clone();
                self.register(&emits)
            })
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::template::tests::{cross, embed};
    use super::*;
    use kairos_domain::Timestamp;

    const SPEC: &str = r#"
        game = "Valorant"
        [[regions]]
        name = "kill_banner"
        rect = [0.42, 0.72, 0.16, 0.12]
        [[regions]]
        name = "center"
        rect = [0.3, 0.3, 0.4, 0.4]
        [[detectors]]
        region = "kill_banner"
        template = "kill.pgm"
        threshold = 0.85
        emits = "kill"
        [[detectors]]
        region = "center"
        template = "death.pgm"
        threshold = 0.85
        emits = "death"
    "#;

    fn analyzer() -> TemplateAnalyzer {
        let spec: GameModuleSpec = toml::from_str(SPEC).unwrap();
        let mut t = HashMap::new();
        t.insert("kill.pgm".to_string(), cross(10, 230, 10));
        t.insert("death.pgm".to_string(), cross(10, 10, 230));
        TemplateAnalyzer::from_spec(spec, &t).unwrap()
    }

    fn frame(region: &str, img: GrayImage) -> RegionFrame {
        RegionFrame {
            region: region.into(),
            at: Timestamp::ZERO,
            width: img.width,
            height: img.height,
            luma: img.pixels,
        }
    }

    fn banner(visible: bool) -> RegionFrame {
        let inner = if visible {
            cross(10, 230, 10)
        } else {
            GrayImage {
                width: 10,
                height: 10,
                pixels: vec![10; 100],
            }
        };
        frame("kill_banner", embed(&inner, 24, 16, 6, 3, 10))
    }

    #[test]
    fn banner_staying_on_screen_counts_once_and_streak_grows() {
        let mut a = analyzer();
        assert_eq!(a.game().as_str(), "valorant");
        assert_eq!(
            a.analyze(&banner(true)),
            [GameEventKind::Kill { streak: 1 }]
        );
        assert!(
            a.analyze(&banner(true)).is_empty(),
            "même bandeau, image suivante"
        );
        assert!(a.analyze(&banner(false)).is_empty());
        assert_eq!(
            a.analyze(&banner(true)),
            [GameEventKind::Kill { streak: 2 }]
        );
    }

    #[test]
    fn death_resets_the_streak() {
        let mut a = analyzer();
        a.analyze(&banner(true));
        a.analyze(&banner(false));
        let death = frame("center", embed(&cross(10, 10, 230), 20, 20, 4, 4, 230));
        assert_eq!(a.analyze(&death), [GameEventKind::Death]);
        assert_eq!(
            a.analyze(&banner(true)),
            [GameEventKind::Kill { streak: 1 }]
        );
    }

    #[test]
    fn unknown_region_is_rejected() {
        let spec: GameModuleSpec =
            toml::from_str(&SPEC.replace("region = \"center\"", "region = \"nulle_part\""))
                .unwrap();
        let mut t = HashMap::new();
        t.insert("kill.pgm".to_string(), cross(10, 230, 10));
        t.insert("death.pgm".to_string(), cross(10, 10, 230));
        assert!(matches!(
            TemplateAnalyzer::from_spec(spec, &t),
            Err(VisionError::UnknownRegion(_))
        ));
    }

    #[test]
    fn emits_accepts_named_objectives() {
        assert_eq!(
            Emits::try_from("objective:spike".to_string()).unwrap(),
            Emits::Objective("spike".into())
        );
        assert!(Emits::try_from("objective:".to_string()).is_err());
    }
}
