//! Fichiers des clips : lecture dans l'interface, export, copie, affichage dans l'Explorateur.
//!
//! L'interface ne peut lire ou manipuler que les fichiers que le moteur lui a donnés
//! (`path` des clips reçus par l'IPC) : pas d'accès au reste du disque.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::Value;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::oneshot;

use crate::bridge::BridgeError;

#[derive(Default)]
pub struct KnownClips(Mutex<HashSet<PathBuf>>);

impl KnownClips {
    /// Retient les `path` trouvés dans une réponse ou une notification du moteur et les
    /// rend lisibles par le lecteur vidéo.
    pub fn learn(&self, app: &AppHandle, value: &Value) {
        let mut found = Vec::new();
        collect_paths(value, &mut found);
        if found.is_empty() {
            return;
        }
        let Ok(mut known) = self.0.lock() else {
            return;
        };
        for path in found {
            if known.insert(path.clone()) {
                let _ = app.asset_protocol_scope().allow_file(&path);
            }
        }
    }

    fn check(&self, path: &str) -> Result<PathBuf, BridgeError> {
        let path = PathBuf::from(path);
        let known = self.0.lock().map(|k| k.contains(&path)).unwrap_or(false);
        if !known {
            return Err(error("clip_not_found", "clip inconnu"));
        }
        if !path.is_file() {
            return Err(error("clip_not_found", "le fichier du clip n'existe plus"));
        }
        Ok(path)
    }
}

fn collect_paths(value: &Value, out: &mut Vec<PathBuf>) {
    match value {
        Value::Object(map) => {
            for (key, v) in map {
                match (key.as_str(), v) {
                    ("path", Value::String(p)) if !p.is_empty() => out.push(PathBuf::from(p)),
                    _ => collect_paths(v, out),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|v| collect_paths(v, out)),
        _ => {}
    }
}

fn error(code: &str, message: impl Into<String>) -> BridgeError {
    BridgeError {
        code: code.into(),
        message: message.into(),
    }
}

/// Nom de fichier proposé à l'export : le titre du clip sans caractères interdits.
fn file_name(title: &str, source: &Path) -> String {
    let clean: String = title
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = clean.trim_matches('.').trim();
    if clean.is_empty() {
        source
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "clip.mp4".into())
    } else {
        format!("{clean}.mp4")
    }
}

/// Chemin au format attendu par l'Explorateur et le presse-papiers (`\` partout).
fn windows_path(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\")
}

/// Ouvre l'Explorateur sur le fichier du clip.
#[tauri::command]
pub fn reveal_clip(known: State<'_, KnownClips>, path: String) -> Result<(), BridgeError> {
    reveal(&known.check(&path)?)
}

/// Ouvre l'Explorateur avec ce fichier sélectionné.
pub fn reveal(path: &Path) -> Result<(), BridgeError> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", windows_path(path)))
            .spawn()
            .map_err(|e| error("internal", e.to_string()))?;
    }
    #[cfg(not(windows))]
    let _ = path;
    Ok(())
}

/// Demande où enregistrer une copie du clip, puis la fait. `None` : annulé.
#[tauri::command]
pub async fn export_clip(
    app: AppHandle,
    known: State<'_, KnownClips>,
    path: String,
    title: String,
) -> Result<Option<String>, BridgeError> {
    let source = known.check(&path)?;
    let (tx, rx) = oneshot::channel();
    app.dialog()
        .file()
        .set_title("Exporter le clip")
        .set_file_name(file_name(&title, &source))
        .add_filter("Vidéo MP4", &["mp4"])
        .save_file(move |chosen| {
            let _ = tx.send(chosen);
        });
    let Some(chosen) = rx.await.ok().flatten() else {
        return Ok(None);
    };
    let dest = chosen
        .into_path()
        .map_err(|e| error("invalid", e.to_string()))?;
    if dest != source {
        tokio::fs::copy(&source, &dest)
            .await
            .map_err(|e| error("internal", format!("copie impossible : {e}")))?;
    }
    Ok(Some(dest.to_string_lossy().into_owned()))
}

/// Demande un dossier (dossier des clips). `None` : annulé.
#[tauri::command]
pub async fn pick_folder(
    app: AppHandle,
    current: Option<String>,
) -> Result<Option<String>, BridgeError> {
    let (tx, rx) = oneshot::channel();
    let mut dialog = app.dialog().file().set_title("Dossier des clips");
    if let Some(dir) = current.map(PathBuf::from).filter(|d| d.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_folder(move |chosen| {
        let _ = tx.send(chosen);
    });
    let Some(chosen) = rx.await.ok().flatten() else {
        return Ok(None);
    };
    let dir = chosen
        .into_path()
        .map_err(|e| error("invalid", e.to_string()))?;
    Ok(Some(windows_path(&dir)))
}

/// Met le fichier du clip dans le presse-papiers : un Ctrl+V dans Discord ou l'Explorateur
/// colle la vidéo elle-même.
#[tauri::command]
pub fn copy_clip(known: State<'_, KnownClips>, path: String) -> Result<(), BridgeError> {
    let path = known.check(&path)?;
    #[cfg(windows)]
    {
        use clipboard_win::{formats::FileList, Clipboard, Setter};
        let text = windows_path(&path);
        let busy = |e| error("internal", format!("presse-papiers indisponible : {e}"));
        let _open = Clipboard::new_attempts(10).map_err(busy)?;
        FileList.write_clipboard(&[text]).map_err(busy)?;
    }
    #[cfg(not(windows))]
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_name_comes_from_a_safe_title() {
        let src = Path::new("C:/clips/2026-12-04_21-40-00.mp4");
        assert_eq!(file_name("Quadra au Vandal", src), "Quadra au Vandal.mp4");
        assert_eq!(file_name("a/b:c?", src), "a b c.mp4");
        assert_eq!(file_name("  ..  ", src), "2026-12-04_21-40-00.mp4");
    }

    #[test]
    fn paths_use_backslashes_for_windows_tools() {
        assert_eq!(windows_path(Path::new(r"C:/a/b\c.mp4")), r"C:\a\b\c.mp4");
    }

    #[test]
    fn finds_clip_paths_anywhere_in_a_reply() {
        let v = serde_json::json!([{ "id": 1, "path": "a.mp4" }, { "clip": { "path": "b.mp4" } }]);
        let mut out = Vec::new();
        collect_paths(&v, &mut out);
        assert_eq!(out, vec![PathBuf::from("a.mp4"), PathBuf::from("b.mp4")]);
    }
}
