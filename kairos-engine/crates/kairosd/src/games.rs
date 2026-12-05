//! Le jeu lancé décide de la session : une par partie, pour tous les jeux reconnus.

use kairos_application::Kairos;

#[cfg(windows)]
pub type Watcher = kairos_infrastructure::windows::GameWatcher;
#[cfg(not(windows))]
pub type Watcher = ();

/// Démarre la reconnaissance des jeux. `None` si elle n'est pas disponible (autre OS, thread
/// impossible) : le moteur marche alors avec une seule session sans jeu.
#[cfg(windows)]
pub fn watch(app: &Kairos) -> Option<Watcher> {
    use kairos_infrastructure::windows::{GameChange, GameWatcher};

    let app = app.clone();
    let watcher = GameWatcher::start(move |change| {
        let result = match &change {
            GameChange::Started(game) => app.game_started(game),
            GameChange::Stopped(game) => app.game_stopped(game),
        };
        match result {
            Ok(Some(session)) => tracing::info!(
                id = session.id.0,
                jeu = session.game.as_ref().map_or("aucun", |g| g.as_str()),
                "session suivante"
            ),
            Ok(None) => {}
            Err(e) => tracing::warn!(error = %e, "changement de jeu non enregistré"),
        }
    });
    match watcher {
        Ok(w) => Some(w),
        Err(e) => {
            tracing::warn!(error = %e, "reconnaissance des jeux indisponible");
            None
        }
    }
}

#[cfg(not(windows))]
pub fn watch(_app: &Kairos) -> Option<Watcher> {
    None
}
