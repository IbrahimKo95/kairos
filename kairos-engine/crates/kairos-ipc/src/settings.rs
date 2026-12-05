//! Réglages du moteur exposés par l'IPC (`config.get`, `config.set`).
//!
//! L'IPC ne connaît pas le fichier de configuration : c'est la racine de composition
//! (`kairosd`) qui le lit, le valide, l'écrit et applique ce qui peut l'être à chaud.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Réponse de `config.get` et `config.set`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsDto {
    /// Contenu du fichier, section par section (mêmes noms que `kairos.toml`).
    pub config: Value,
    /// Emplacement du fichier.
    pub path: String,
    /// Des réglages enregistrés ne prendront effet qu'au prochain démarrage du moteur.
    pub restart_required: bool,
}

/// Refus d'un réglage : message lisible, en français.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsError(pub String);

pub trait SettingsPort: Send + Sync {
    /// # Errors
    /// Fichier illisible.
    fn get(&self) -> Result<SettingsDto, SettingsError>;

    /// Valide, enregistre, puis applique à chaud ce qui peut l'être.
    ///
    /// # Errors
    /// Valeur invalide (rien n'est alors enregistré) ou écriture impossible.
    fn set(&self, config: Value) -> Result<SettingsDto, SettingsError>;
}
