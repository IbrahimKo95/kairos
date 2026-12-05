//! Détection d'événements à l'image, sans toucher au jeu (compatible anticheat).
//!
//! Principe : le pipeline de capture réduit quelques petites zones de l'écran sur le GPU
//! (killfeed, bandeau de kill…), 2 à 4 fois par seconde, et nous les envoie en niveaux de gris.
//! Chaque jeu est décrit par un fichier TOML (zones + modèles d'image), mis à jour
//! indépendamment du moteur quand l'éditeur change son interface.

mod analyzer;
mod template;

pub use analyzer::{
    DetectorSpec, Emits, GameModuleSpec, RegionSpec, TemplateAnalyzer, VisionError,
};
pub use template::{GrayImage, TemplateMatcher};
