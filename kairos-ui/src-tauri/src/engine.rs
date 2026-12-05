//! Le moteur `kairosd`, lancé et surveillé par l'interface.
//!
//! - Au démarrage de l'interface, s'il ne répond pas déjà, il est lancé sans fenêtre.
//! - Il survit à la fermeture de l'interface : l'enregistrement continue en arrière-plan.
//! - Sa sortie va dans `logs/kairosd.log`, à côté de ses données (`%APPDATA%\Kairos`).
//! - S'il s'arrête tout seul, l'interface le dit (`crashed`) ; s'il tournait depuis plus
//!   d'une minute, il est relancé une fois, sans boucle de redémarrages.
//! - Redémarrer = demander l'arrêt par l'IPC (`engine.shutdown`), attendre la fin du
//!   processus (pid donné par `hello`), puis relancer.
//!
//! L'état est envoyé à l'interface par l'événement `kairos://engine`.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::bridge::{self, Bridge, BridgeError};

/// Le temps d'ouvrir la capture et le canal IPC, même sur un PC lent.
const START_TIMEOUT: Duration = Duration::from_secs(20);
/// Le temps de finir d'écrire un clip en cours et de fermer la session.
const STOP_TIMEOUT: Duration = Duration::from_secs(15);
/// Un plantage après au moins ce temps de marche relance le moteur une fois.
const RELAUNCH_AFTER: Duration = Duration::from_secs(60);
/// Laisse le pont tenter sa première connexion avant de lancer un second moteur.
const FIRST_LOOK: Duration = Duration::from_millis(1200);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Rien de tenté pour l'instant.
    Idle,
    Starting,
    Running,
    Stopping,
    /// Arrêté normalement (à la demande ou de l'extérieur).
    Stopped,
    /// `kairosd` introuvable à côté de l'application.
    Missing,
    /// Le processus s'est terminé avec une erreur.
    Crashed,
}

#[derive(Debug, Clone, Serialize)]
pub struct EngineState {
    pub phase: Phase,
    /// Précision lisible : dernière ligne du journal, chemin cherché…
    pub detail: Option<String>,
    /// Journal du dernier lancement par l'interface.
    pub log: Option<String>,
}

#[derive(Default)]
struct Inner {
    action: Option<Phase>,
    missing: Option<String>,
    crash: Option<String>,
    stopped: bool,
    /// Lancement en cours de surveillance : un plantage d'un lancement plus ancien est ignoré.
    generation: u64,
    spawned_at: Option<Instant>,
    expect_exit: bool,
    exited: bool,
    log: Option<PathBuf>,
}

#[derive(Default)]
pub struct Supervisor {
    inner: Mutex<Inner>,
    /// Une seule opération (lancer, arrêter, redémarrer) à la fois.
    busy: tokio::sync::Mutex<()>,
}

impl Supervisor {
    fn with<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut inner)
    }

    fn state(&self, connected: bool) -> EngineState {
        self.with(|i| {
            let log = i.log.as_ref().map(|p| p.to_string_lossy().into_owned());
            let (phase, detail) = if let Some(action) = i.action {
                (action, None)
            } else if connected {
                (Phase::Running, None)
            } else if let Some(path) = &i.missing {
                (Phase::Missing, Some(path.clone()))
            } else if let Some(why) = &i.crash {
                (Phase::Crashed, Some(why.clone()))
            } else if i.stopped {
                (Phase::Stopped, None)
            } else {
                (Phase::Idle, None)
            };
            EngineState { phase, detail, log }
        })
    }
}

fn connected(app: &AppHandle) -> bool {
    app.state::<Bridge>().connected.load(Ordering::SeqCst)
}

/// Envoie l'état courant à l'interface. Appelé à chaque changement (connexion comprise).
pub fn publish(app: &AppHandle) {
    let state = app.state::<Supervisor>().state(connected(app));
    let _ = app.emit("kairos://engine", state);
}

/// Au démarrage de l'interface : lance le moteur s'il ne tourne pas déjà.
pub fn autostart(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_LOOK).await;
        if !connected(&app) {
            let _ = launch(&app).await;
        }
    });
}

// --- Commandes ---------------------------------------------------------------

#[tauri::command]
pub fn engine_state(app: AppHandle, sup: State<'_, Supervisor>) -> EngineState {
    sup.state(connected(&app))
}

/// Lance le moteur s'il ne tourne pas, et attend qu'il réponde.
#[tauri::command]
pub async fn start_engine(app: AppHandle) -> Result<EngineState, BridgeError> {
    launch(&app).await
}

/// Arrête le moteur proprement (l'enregistrement s'arrête aussi).
#[tauri::command]
pub async fn stop_engine(app: AppHandle) -> Result<EngineState, BridgeError> {
    let sup = app.state::<Supervisor>();
    let _busy = sup.busy.lock().await;
    stop(&app).await?;
    Ok(sup.state(connected(&app)))
}

/// Arrête puis relance le moteur : applique les réglages qui l'exigent.
#[tauri::command]
pub async fn restart_engine(app: AppHandle) -> Result<EngineState, BridgeError> {
    {
        let sup = app.state::<Supervisor>();
        let _busy = sup.busy.lock().await;
        stop(&app).await?;
    }
    launch(&app).await
}

/// Montre le journal du moteur dans l'Explorateur.
#[tauri::command]
pub fn reveal_engine_log(sup: State<'_, Supervisor>) -> Result<(), BridgeError> {
    let log = sup
        .with(|i| i.log.clone())
        .filter(|p| p.is_file())
        .ok_or_else(|| BridgeError::new("not_found", "pas encore de journal"))?;
    crate::files::reveal(&log)
}

// --- Lancement ---------------------------------------------------------------

async fn launch(app: &AppHandle) -> Result<EngineState, BridgeError> {
    let sup = app.state::<Supervisor>();
    let _busy = sup.busy.lock().await;
    if connected(app) {
        return Ok(sup.state(true));
    }

    let Some(exe) = engine_path() else {
        let looked = expected_path().map(|p| p.to_string_lossy().into_owned());
        sup.with(|i| i.missing = Some(looked.unwrap_or_else(|| "kairosd".into())));
        publish(app);
        return Err(BridgeError::new(
            "engine_missing",
            "le moteur kairosd est introuvable à côté de l'application",
        ));
    };

    sup.with(|i| {
        i.action = Some(Phase::Starting);
        i.missing = None;
        i.crash = None;
        i.stopped = false;
    });
    publish(app);

    let generation = match spawn(app, &exe) {
        Ok(generation) => generation,
        Err(e) => {
            sup.with(|i| {
                i.action = None;
                i.crash = Some(format!("lancement impossible : {e}"));
            });
            publish(app);
            return Err(BridgeError::new("engine_crashed", e.to_string()));
        }
    };

    // Attend que le pont se connecte, ou que le processus s'arrête.
    let deadline = Instant::now() + START_TIMEOUT;
    let result = loop {
        if connected(app) {
            break Ok(());
        }
        if sup.with(|i| i.generation == generation && i.exited) {
            break Err(BridgeError::new(
                "engine_crashed",
                "le moteur s'est arrêté au démarrage",
            ));
        }
        if Instant::now() > deadline {
            break Err(BridgeError::new("timeout", "le moteur ne répond pas"));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    sup.with(|i| i.action = None);
    publish(app);
    result.map(|()| sup.state(connected(app)))
}

/// Démarre `kairosd` sans fenêtre et surveille sa fin. Renvoie le numéro du lancement.
fn spawn(app: &AppHandle, exe: &Path) -> std::io::Result<u64> {
    let args = engine_args();
    let log = log_path(app, &args);
    let out = open_log(&log)?;

    let mut cmd = tokio::process::Command::new(exe);
    cmd.args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(out)
        .kill_on_drop(false);
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    {
        // Pas de console, et pas de Ctrl+C reçu en même temps que l'interface.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    let mut child = cmd.spawn()?;

    let sup = app.state::<Supervisor>();
    let generation = sup.with(|i| {
        i.generation += 1;
        i.spawned_at = Some(Instant::now());
        i.expect_exit = false;
        i.exited = false;
        i.log = Some(log.clone());
        i.generation
    });

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let status = child.wait().await;
        let sup = app.state::<Supervisor>();
        let relaunch = sup.with(|i| {
            if i.generation != generation {
                return false;
            }
            i.exited = true;
            let clean = matches!(&status, Ok(s) if s.success());
            if i.expect_exit || clean {
                i.stopped = true;
                return false;
            }
            let code = match &status {
                Ok(s) => s
                    .code()
                    .map_or("arrêt inattendu".into(), |c| format!("code {c}")),
                Err(e) => e.to_string(),
            };
            i.crash = Some(match crash_reason(&log) {
                Some(reason) => format!("{reason} ({code})"),
                None => format!("Il s’est arrêté sans prévenir ({code})."),
            });
            i.spawned_at.is_some_and(|t| t.elapsed() >= RELAUNCH_AFTER)
        });
        publish(&app);
        if relaunch {
            tokio::time::sleep(Duration::from_secs(2)).await;
            if !connected(&app) {
                let _ = launch(&app).await;
            }
        }
    });
    Ok(generation)
}

// --- Arrêt -------------------------------------------------------------------

/// Demande l'arrêt par l'IPC et attend la fin du processus. À appeler sous `busy`.
async fn stop(app: &AppHandle) -> Result<(), BridgeError> {
    if !connected(app) {
        return Ok(());
    }
    let sup = app.state::<Supervisor>();
    let hello = bridge::request(app, "hello", None).await?;
    let pid = hello
        .get("pid")
        .and_then(Value::as_u64)
        .and_then(|p| u32::try_from(p).ok());

    sup.with(|i| {
        i.action = Some(Phase::Stopping);
        i.expect_exit = true;
    });
    publish(app);

    let result = async {
        bridge::request(app, "engine.shutdown", None).await?;
        let ended = match pid {
            Some(pid) => wait_exit(pid, STOP_TIMEOUT).await,
            // Moteur d'avant `pid` : on se contente de la fin de la connexion.
            None => wait_disconnect(app, STOP_TIMEOUT).await,
        };
        if ended {
            Ok(())
        } else {
            Err(BridgeError::new("timeout", "le moteur ne s'arrête pas"))
        }
    }
    .await;

    sup.with(|i| {
        i.action = None;
        if result.is_ok() {
            i.stopped = true;
            i.crash = None;
        }
    });
    // Le pont signale la coupure dans la seconde : on l'attend pour un état juste.
    wait_disconnect(app, Duration::from_secs(2)).await;
    publish(app);
    result
}

async fn wait_disconnect(app: &AppHandle, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while connected(app) {
        if Instant::now() > deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    true
}

/// Attend la fin du processus `pid`. `true` s'il est terminé (ou n'existe plus).
#[cfg(windows)]
async fn wait_exit(pid: u32, timeout: Duration) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };
    let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
    tauri::async_runtime::spawn_blocking(move || {
        // SAFETY : OpenProcess ne fait que demander un handle ; un échec (processus déjà
        // terminé) renvoie null, testé avant usage.
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        if handle.is_null() {
            return true;
        }
        // SAFETY : handle valide, ouvert ci-dessus avec le droit SYNCHRONIZE, fermé une
        // seule fois juste après.
        let waited = unsafe { WaitForSingleObject(handle, ms) };
        unsafe { CloseHandle(handle) };
        waited == WAIT_OBJECT_0
    })
    .await
    .unwrap_or(false)
}

#[cfg(not(windows))]
async fn wait_exit(_pid: u32, timeout: Duration) -> bool {
    // Hors Windows (développement seulement) : la fin du canal suffit.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _ = timeout;
    true
}

// --- Emplacements ------------------------------------------------------------

#[cfg(windows)]
const ENGINE_FILE: &str = "kairosd.exe";
#[cfg(not(windows))]
const ENGINE_FILE: &str = "kairosd";

/// Là où l'installeur (et `tauri dev`) dépose le moteur : à côté de l'application.
fn expected_path() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join(ENGINE_FILE))
}

/// `KAIROS_ENGINE` d'abord (développement), sinon à côté de l'application.
fn engine_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("KAIROS_ENGINE").map(PathBuf::from) {
        return path.is_file().then_some(path);
    }
    expected_path().filter(|p| p.is_file())
}

/// Arguments du moteur. Normalement aucun : il lit `kairos.toml`. En développement,
/// `KAIROS_ENGINE_ARGS` (ex. flux de test) et le canal de `KAIROS_IPC_NAME`.
fn engine_args() -> Vec<String> {
    let mut args = Vec::new();
    if cfg!(debug_assertions) {
        if let Ok(extra) = std::env::var("KAIROS_ENGINE_ARGS") {
            args.extend(extra.split_whitespace().map(String::from));
        }
    }
    if let Ok(name) = std::env::var("KAIROS_IPC_NAME") {
        if !args.iter().any(|a| a == "--ipc-name") {
            args.extend(["--ipc-name".into(), name]);
        }
    }
    args
}

/// `logs/kairosd.log` dans le dossier de données du moteur.
fn log_path(app: &AppHandle, args: &[String]) -> PathBuf {
    data_dir_of(app, args).join("logs").join("kairosd.log")
}

/// Dossier de données du moteur (`--data-dir` s'il est donné), `%APPDATA%\Kairos` sinon.
fn data_dir_of(app: &AppHandle, args: &[String]) -> PathBuf {
    args.iter()
        .position(|a| a == "--data-dir")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
        .or_else(|| app.path().data_dir().ok().map(|d| d.join("Kairos")))
        .unwrap_or_else(std::env::temp_dir)
}

/// Dossier de données utilisé par le moteur que l'application lance.
pub fn data_dir(app: &AppHandle) -> PathBuf {
    data_dir_of(app, &engine_args())
}

/// Arrête le moteur pour quitter Kairos (sans erreur s'il ne tournait pas).
pub async fn shutdown(app: &AppHandle) {
    let sup = app.state::<Supervisor>();
    let _busy = sup.busy.lock().await;
    let _ = stop(app).await;
}

/// Ouvre le journal du nouveau lancement ; le précédent est gardé en `kairosd.1.log`.
fn open_log(path: &Path) -> std::io::Result<std::fs::File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if path.is_file() {
        let _ = std::fs::rename(path, path.with_extension("1.log"));
    }
    std::fs::File::create(path)
}

/// Pourquoi le moteur s'est arrêté : la dernière erreur de la fin du journal (`Error: …`
/// renvoyé par `main`, ligne `ERROR`, panique), sans horodatage. `None` s'il n'y en a pas.
fn crash_reason(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let reason = text.lines().rev().take(40).find_map(|line| {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("Error: ") {
            return Some(rest);
        }
        if let Some((_, rest)) = line.split_once(" ERROR ") {
            // « kairosd::module: message » : on garde le message.
            return Some(rest.split_once(": ").map_or(rest, |(_, m)| m));
        }
        line.contains("panicked").then_some(line)
    })?;
    Some(reason.trim().chars().take(240).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crash_reason_is_the_last_error_of_the_log() {
        let dir = std::env::temp_dir().join(format!("kairos-ui-log-{}", std::process::id()));
        let path = dir.join("logs").join("kairosd.log");
        open_log(&path).unwrap();
        let write = |text: &str| std::fs::write(&path, text).unwrap();
        write(
            "2026Z  INFO kairosd: capture démarrée
Error: aucun encodeur

",
        );
        assert_eq!(crash_reason(&path).as_deref(), Some("aucun encodeur"));
        write(
            "2026Z ERROR kairosd::capture: carte graphique perdue
2026Z  INFO kairosd: fin
",
        );
        assert_eq!(
            crash_reason(&path).as_deref(),
            Some("carte graphique perdue")
        );
        // Tué de l'extérieur : rien d'utile dans le journal.
        write(
            "2026Z  INFO kairos_ipc: IPC prête
",
        );
        assert_eq!(crash_reason(&path), None);
        // Le lancement suivant garde l'ancien journal.
        open_log(&path).unwrap();
        assert!(path.with_extension("1.log").is_file());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn state_prefers_what_is_happening_now() {
        let sup = Supervisor::default();
        assert_eq!(sup.state(false).phase, Phase::Idle);
        sup.with(|i| i.crash = Some("code 1".into()));
        assert_eq!(sup.state(false).phase, Phase::Crashed);
        // Connecté (par exemple à un moteur lancé à la main) : il tourne.
        assert_eq!(sup.state(true).phase, Phase::Running);
        sup.with(|i| i.action = Some(Phase::Stopping));
        assert_eq!(sup.state(true).phase, Phase::Stopping);
    }
}
