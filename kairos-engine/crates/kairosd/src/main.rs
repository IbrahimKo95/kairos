//! # kairosd — racine de composition
//!
//! Seul endroit où les couches se rencontrent : on choisit les adaptateurs concrets,
//! on les injecte dans l'application, puis on branche les points d'entrée (capture, IPC, tick).
#![forbid(unsafe_code)]

mod cli;
mod games;
mod hotkey;
mod settings;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use kairos_application::ports::{Clock, MediaSource};
use kairos_application::{Kairos, KairosDeps};
use kairos_domain::{GameId, VideoCodec, VideoFormat};
use kairos_infrastructure::clock::SystemClock;
use kairos_infrastructure::config::AppConfig;
use kairos_infrastructure::dev::FileReplaySource;
use kairos_infrastructure::mux::{Mp4ClipMuxer, Mp4StreamMuxer};
use kairos_infrastructure::sqlite::SqliteStore;
use kairos_infrastructure::storage::FsClipStorage;
use kairos_ipc::{endpoint_for, serve, IpcNotifier, SettingsPort};
use tracing_subscriber::EnvFilter;

use crate::cli::{default_data_dir, Args, HELP};
use crate::hotkey::HotkeySlot;
use crate::settings::ConfigFile;

fn main() -> Result<()> {
    let Some(args) = Args::parse(std::env::args().skip(1))? else {
        print!("{HELP}");
        return Ok(());
    };
    // Lancé par l'interface, la sortie va dans un fichier : pas de codes couleur.
    tracing_subscriber::fmt()
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout()))
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    // Peu de threads : le moteur doit rester discret pendant que l'utilisateur joue.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .thread_name("kairos-rt")
        .enable_all()
        .build()?;
    runtime.block_on(run(args))
}

async fn run(args: Args) -> Result<()> {
    // --- Configuration -----------------------------------------------------
    let data_dir = args.data_dir.clone().unwrap_or_else(default_data_dir);
    let config_path = args
        .config
        .clone()
        .unwrap_or_else(|| data_dir.join("kairos.toml"));
    let _single = lock_data_dir(&data_dir)?;
    let mut config = AppConfig::load_or_default(&config_path)?;
    if !config_path.exists() {
        config.save(&config_path)?;
        tracing::info!(path = %config_path.display(), "configuration par défaut créée");
    }
    // Ce que contient le fichier, avant les options de la ligne de commande : c'est ce que
    // l'interface affiche et modifie.
    let file_config = config.clone();
    if let Some(dir) = &args.clips_dir {
        config.clips.directory.clone_from(dir);
    }

    // --- Adaptateurs -------------------------------------------------------
    let clock = Arc::new(SystemClock::new());
    let store = Arc::new(SqliteStore::open(&data_dir.join("kairos.db"))?);
    let notifier = IpcNotifier::new();
    let deps = KairosDeps {
        clock: clock.clone(),
        sessions: store.clone(),
        games: store.clone(),
        clips: store.clone(),
        events: store.clone(),
        inputs: store,
        storage: Arc::new(FsClipStorage::new(&config.clips.directory)),
        muxer: Arc::new(Mp4ClipMuxer::new()),
        streams: Arc::new(Mp4StreamMuxer::new()),
        notifier: Arc::new(notifier.clone()),
    };

    // --- Application -------------------------------------------------------
    let app = Kairos::new(
        deps,
        config.replay_limits()?,
        config.auto_clip_policy(),
        config.default_clip_length(),
    );
    app.set_match_games(config.match_games());

    // --- Capture -----------------------------------------------------------
    let mut source = build_source(&args, &config, clock.clone())?;
    if let Some(source) = source.as_mut() {
        app.media_ready(source.layout());
        source.start(app.packet_sink())?;
        tracing::info!(layout = ?source.layout().video, "capture démarrée");
    }
    let session = app.start_session(args.game.as_deref().map(GameId::new))?;
    tracing::info!(id = session.id.0, "session démarrée");
    // Jeu imposé (`--game`, développement) : pas de détection.
    let _games = if args.game.is_none() {
        games::watch(&app)
    } else {
        None
    };

    // --- Raccourci clavier et réglages modifiables par l'IPC -------------------
    let hotkey = HotkeySlot::new(&app);
    hotkey.start(&config)?;
    let settings: Arc<dyn SettingsPort> = Arc::new(ConfigFile::new(
        config_path,
        file_config,
        app.clone(),
        hotkey,
    ));

    // --- Auto-clip : vérifie 4 fois par seconde si un clip automatique est dû -----
    let ticker = {
        let app = app.clone();
        tokio::spawn(async move {
            let mut every = tokio::time::interval(Duration::from_millis(250));
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                every.tick().await;
                let app = app.clone();
                match tokio::task::spawn_blocking(move || app.tick()).await {
                    Ok(Err(e)) => tracing::warn!(error = %e, "clip automatique non sauvegardé"),
                    Err(e) => tracing::error!(error = %e, "tâche auto-clip interrompue"),
                    Ok(Ok(_)) => {}
                }
            }
        })
    };

    // --- IPC jusqu'à Ctrl+C ---------------------------------------------------
    let endpoint = endpoint_for(args.ipc_name.as_deref().unwrap_or(&config.ipc.name));
    let shutdown = async {
        let _ = tokio::signal::ctrl_c().await;
        tracing::info!("arrêt demandé");
    };
    serve(
        app.clone(),
        clock as Arc<dyn Clock>,
        Some(settings),
        notifier,
        endpoint,
        shutdown,
    )
    .await?;

    // --- Arrêt propre --------------------------------------------------------
    ticker.abort();
    if let Some(mut s) = source {
        tokio::task::spawn_blocking(move || s.stop())
            .await
            .context("arrêt de la capture")?;
    }
    if let Err(e) = app.end_session() {
        tracing::debug!(error = %e, "pas de session à clore");
    }
    tracing::info!("moteur arrêté");
    Ok(())
}

/// Un seul moteur par dossier de données : un second (lancé par l'interface alors qu'un
/// premier tourne déjà, par exemple) s'arrête avant de toucher à la base ou à la capture.
/// Le verrou est rendu par le système à la fin du processus, même en cas de plantage.
fn lock_data_dir(data_dir: &Path) -> Result<std::fs::File> {
    std::fs::create_dir_all(data_dir)
        .with_context(|| format!("création de {}", data_dir.display()))?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data_dir.join("kairosd.lock"))
        .context("verrou du moteur")?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => {
            anyhow::bail!(
                "un autre moteur Kairos tourne déjà sur {}",
                data_dir.display()
            )
        }
        Err(std::fs::TryLockError::Error(e)) => Err(e).context("verrou du moteur"),
    }
}

fn build_source(
    args: &Args,
    config: &AppConfig,
    clock: Arc<SystemClock>,
) -> Result<Option<Box<dyn MediaSource>>> {
    if let Some(video) = &args.dev_video {
        let format = VideoFormat {
            codec: VideoCodec::H264,
            width: args.dev_size.0,
            height: args.dev_size.1,
            fps: args.dev_fps,
        };
        let source = FileReplaySource::open(video, args.dev_audio.as_deref(), format, clock)?;
        return Ok(Some(Box::new(source)));
    }
    screen_source(config, clock)
}

/// Capture de l'écran principal, encodée par la carte graphique (tout fabricant), et pistes
/// audio séparées par application.
#[cfg(windows)]
#[allow(clippy::unnecessary_wraps)] // même signature que la version non Windows
fn screen_source(
    config: &AppConfig,
    clock: Arc<SystemClock>,
) -> Result<Option<Box<dyn MediaSource>>> {
    use kairos_infrastructure::windows::{
        AppAudio, AudioSettings, CaptureSettings, WindowsCaptureSource,
    };
    let settings = CaptureSettings {
        fps: config.video.fps,
        max_height: config.video.max_height,
        bitrate_kbps: config.video.bitrate_kbps,
    };
    let audio = config.audio.enabled.then(|| AudioSettings {
        apps: config
            .audio
            .apps
            .iter()
            .filter(|a| a.enabled)
            .map(|a| AppAudio {
                label: a.name.clone(),
                kind: a.kind.into(),
                processes: a.processes.clone(),
            })
            .collect(),
        microphone: config.audio.microphone,
        bitrate_kbps: config.audio.bitrate_kbps,
    });
    let source =
        WindowsCaptureSource::new(settings, audio.as_ref(), clock).context("capture de l'écran")?;
    Ok(Some(Box::new(source)))
}

#[cfg(not(windows))]
#[allow(clippy::unnecessary_wraps)]
fn screen_source(
    _config: &AppConfig,
    _clock: Arc<SystemClock>,
) -> Result<Option<Box<dyn MediaSource>>> {
    tracing::warn!("pas de capture d'écran hors Windows : lance avec --dev-video");
    Ok(None)
}
