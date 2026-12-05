//! Lecture du nom et de l'icône d'un exécutable, sur un programme présent sur tout Windows.
#![cfg(windows)]
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use kairos_infrastructure::games::identify;
use kairos_infrastructure::windows::{icon_of, names_of};

fn notepad() -> PathBuf {
    let windir =
        std::env::var_os("WINDIR").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    windir.join("System32").join("notepad.exe")
}

#[test]
fn reads_the_icon_of_an_executable_as_png() {
    let png = icon_of(&notepad()).expect("icône du Bloc-notes");
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert!(png.len() > 500, "{}", png.len());
}

#[test]
fn reads_the_names_of_an_executable() {
    let (product, description) = names_of(&notepad());
    assert!(product.is_some() || description.is_some());
    // Pas de dossier de bibliothèque : le nom vient de l'exécutable.
    let path = notepad().to_string_lossy().into_owned();
    let (_, name) = identify(&path, product.as_deref(), description.as_deref());
    assert!(!name.is_empty() && !name.ends_with(".exe"), "{name}");
}
