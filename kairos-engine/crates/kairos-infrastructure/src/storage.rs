//! Rangement des clips sur le disque :
//! `<dossier>/<jeu>/<AAAA-MM-JJ>/<HHhMM-SS>_<titre>.mp4`, en heure locale.

use std::path::{Path, PathBuf};

use chrono::{Local, TimeZone};
use kairos_application::ports::{ClipStorage, PortError, PortErrorKind, PortResult};
use kairos_domain::GameId;

#[derive(Debug, Clone)]
pub struct FsClipStorage {
    root: PathBuf,
}

impl FsClipStorage {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
}

/// Titre → nom de fichier sûr sur tous les systèmes (ASCII, sans caractères réservés).
#[must_use]
pub fn slugify(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for c in title.chars() {
        let mapped = match c {
            'à' | 'â' | 'ä' | 'á' | 'À' | 'Â' => 'a',
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' => 'e',
            'î' | 'ï' | 'í' | 'Î' => 'i',
            'ô' | 'ö' | 'ó' | 'Ô' => 'o',
            'ù' | 'û' | 'ü' | 'ú' | 'Ù' | 'Û' => 'u',
            'ç' | 'Ç' => 'c',
            c if c.is_ascii_alphanumeric() => c.to_ascii_lowercase(),
            _ => '-',
        };
        if mapped == '-' && (out.is_empty() || out.ends_with('-')) {
            continue;
        }
        out.push(mapped);
    }
    let trimmed = out.trim_end_matches('-');
    let mut slug: String = trimmed.chars().take(60).collect();
    if slug.is_empty() {
        slug.push_str("clip");
    }
    slug
}

impl ClipStorage for FsClipStorage {
    fn path_for(
        &self,
        game: Option<&GameId>,
        created_at_unix_ms: i64,
        title: &str,
    ) -> PortResult<PathBuf> {
        let when = Local
            .timestamp_millis_opt(created_at_unix_ms)
            .single()
            .ok_or_else(|| {
                PortError::new(PortErrorKind::InvalidData, "date de création invalide")
            })?;
        let dir = self
            .root
            .join(game.map_or("autres", GameId::as_str))
            .join(when.format("%Y-%m-%d").to_string());
        std::fs::create_dir_all(&dir).map_err(|e| {
            PortError::with_source(
                PortErrorKind::Storage,
                format!("création de {}", dir.display()),
                e,
            )
        })?;

        let stem = format!("{}_{}", when.format("%Hh%M-%S"), slugify(title));
        let mut candidate = dir.join(format!("{stem}.mp4"));
        let mut n = 2;
        while candidate.exists() {
            candidate = dir.join(format!("{stem}-{n}.mp4"));
            n += 1;
        }
        Ok(candidate)
    }

    fn remove(&self, path: &Path) -> PortResult<()> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(PortError::with_source(
                PortErrorKind::Storage,
                format!("suppression de {}", path.display()),
                e,
            )),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn slug_is_safe_and_readable() {
        assert_eq!(slugify("Quadra kill"), "quadra-kill");
        assert_eq!(slugify("Objectif : baron volé !"), "objectif-baron-vole");
        assert_eq!(slugify("///"), "clip");
    }

    #[test]
    fn paths_are_grouped_by_game_and_day_and_never_collide() {
        let dir = tempfile::tempdir().unwrap();
        let storage = FsClipStorage::new(dir.path());
        let game = GameId::new("valorant");
        let a = storage
            .path_for(Some(&game), 1_764_000_000_000, "Ace")
            .unwrap();
        std::fs::write(&a, b"x").unwrap();
        let b = storage
            .path_for(Some(&game), 1_764_000_000_000, "Ace")
            .unwrap();
        assert_ne!(a, b);
        assert!(a.starts_with(dir.path().join("valorant")));
        storage.remove(&a).unwrap();
        storage.remove(&a).unwrap(); // idempotent
    }
}
