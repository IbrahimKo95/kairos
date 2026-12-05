//! Serveur IPC : accepte les connexions locales et relie chaque ligne JSON au dispatcher.

use std::future::Future;
use std::sync::Arc;

use kairos_application::ports::Clock;
use kairos_application::Kairos;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::Notify;

use crate::dispatch::{error, Dispatcher};
use crate::notifier::IpcNotifier;
use crate::protocol::{Push, Request, RequestEnvelope, ResponseEnvelope};
use crate::settings::SettingsPort;

/// Une requête plus longue est refusée (protection contre un client défaillant).
const MAX_LINE: usize = 1024 * 1024;

#[derive(Debug, Error)]
pub enum IpcError {
    #[error("ouverture du canal IPC {endpoint} impossible")]
    Bind {
        endpoint: String,
        source: std::io::Error,
    },
    #[error("erreur du canal IPC")]
    Io(#[from] std::io::Error),
}

/// Adresse du canal pour un nom donné.
#[must_use]
pub fn endpoint_for(name: &str) -> String {
    if cfg!(windows) {
        format!(r"\\.\pipe\{name}")
    } else {
        std::env::temp_dir()
            .join(format!("{name}.sock"))
            .to_string_lossy()
            .into_owned()
    }
}

/// Sert jusqu'à ce que `shutdown` se termine ou qu'un client demande `engine.shutdown`. Sans
/// `settings`, `config.get` et `config.set` répondent `unsupported`.
///
/// # Errors
/// Canal impossible à ouvrir.
pub async fn serve(
    app: Kairos,
    clock: Arc<dyn Clock>,
    settings: Option<Arc<dyn SettingsPort>>,
    notifier: IpcNotifier,
    endpoint: String,
    shutdown: impl Future<Output = ()> + Send,
) -> Result<(), IpcError> {
    let stop = Arc::new(Notify::new());
    let dispatcher = Dispatcher {
        app,
        clock,
        settings,
        stop: stop.clone(),
    };
    let shutdown = async move {
        tokio::select! {
            () = shutdown => {}
            () = stop.notified() => tracing::info!("arrêt demandé par l'IPC"),
        }
    };
    platform::serve(dispatcher, notifier, endpoint, shutdown).await
}

async fn respond(dispatcher: &Dispatcher, line: String) -> ResponseEnvelope {
    if line.len() > MAX_LINE {
        return ResponseEnvelope::Err {
            id: None,
            error: error("invalid_request", "requête trop longue"),
        };
    }
    let envelope: RequestEnvelope = match serde_json::from_str(&line) {
        Ok(e) => e,
        Err(e) => {
            let id = serde_json::from_str::<serde_json::Value>(&line)
                .ok()
                .and_then(|v| v.get("id")?.as_u64());
            return ResponseEnvelope::Err {
                id,
                error: error("invalid_request", e.to_string()),
            };
        }
    };
    let id = envelope.id;
    if envelope.request == Request::Shutdown {
        // Laisse le temps d'écrire la réponse avant de fermer le canal.
        let stop = dispatcher.stop.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            stop.notify_one();
        });
    }
    let d = dispatcher.clone();
    match tokio::task::spawn_blocking(move || d.handle(envelope.request)).await {
        Ok(Ok(ok)) => ResponseEnvelope::Ok { id, ok },
        Ok(Err(e)) => ResponseEnvelope::Err {
            id: Some(id),
            error: e,
        },
        Err(join) => ResponseEnvelope::Err {
            id: Some(id),
            error: error("internal", join.to_string()),
        },
    }
}

async fn write_line<W: AsyncWrite + Unpin>(
    w: &mut W,
    value: &impl serde::Serialize,
) -> std::io::Result<()> {
    let mut bytes = serde_json::to_vec(value).map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    w.write_all(&bytes).await?;
    w.flush().await
}

pub(crate) async fn handle_connection<S>(
    stream: S,
    dispatcher: Dispatcher,
    mut pushes: broadcast::Receiver<Push>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (reader, mut writer) = tokio::io::split(stream);
    let mut lines = BufReader::new(reader).lines();
    loop {
        tokio::select! {
            line = lines.next_line() => match line {
                Ok(Some(line)) if line.trim().is_empty() => {}
                Ok(Some(line)) => {
                    let response = respond(&dispatcher, line).await;
                    if write_line(&mut writer, &response).await.is_err() { break; }
                }
                Ok(None) | Err(_) => break,
            },
            push = pushes.recv() => match push {
                Ok(p) => if write_line(&mut writer, &p).await.is_err() { break; },
                Err(RecvError::Lagged(n)) => tracing::warn!(n, "client IPC trop lent, notifications perdues"),
                Err(RecvError::Closed) => break,
            },
        }
    }
}

#[cfg(unix)]
mod platform {
    use super::{handle_connection, Dispatcher, IpcError, IpcNotifier};
    use std::future::Future;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use tokio::net::UnixListener;

    pub(super) async fn serve(
        dispatcher: Dispatcher,
        notifier: IpcNotifier,
        endpoint: String,
        shutdown: impl Future<Output = ()> + Send,
    ) -> Result<(), IpcError> {
        let path = PathBuf::from(&endpoint);
        let _ = std::fs::remove_file(&path); // socket orphelin d'un arrêt brutal
        let listener = UnixListener::bind(&path).map_err(|source| IpcError::Bind {
            endpoint: endpoint.clone(),
            source,
        })?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        tracing::info!(%endpoint, "IPC prête");
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                accepted = listener.accept() => {
                    let (stream, _) = accepted?;
                    tokio::spawn(handle_connection(stream, dispatcher.clone(), notifier.subscribe()));
                }
                () = &mut shutdown => break,
            }
        }
        let _ = std::fs::remove_file(&path);
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    //! Named pipe local, validé sous Windows par le test de bout en bout de `kairosd`.
    use super::{handle_connection, Dispatcher, IpcError, IpcNotifier};
    use std::future::Future;
    use tokio::net::windows::named_pipe::ServerOptions;

    pub(super) async fn serve(
        dispatcher: Dispatcher,
        notifier: IpcNotifier,
        endpoint: String,
        shutdown: impl Future<Output = ()> + Send,
    ) -> Result<(), IpcError> {
        // `first_pipe_instance` : échoue si un autre kairosd tourne déjà.
        let mut server = ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create(&endpoint)
            .map_err(|source| IpcError::Bind {
                endpoint: endpoint.clone(),
                source,
            })?;
        tracing::info!(%endpoint, "IPC prête");
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                connected = server.connect() => {
                    connected?;
                    let client = server;
                    server = ServerOptions::new().reject_remote_clients(true).create(&endpoint)?;
                    tokio::spawn(handle_connection(client, dispatcher.clone(), notifier.subscribe()));
                }
                () = &mut shutdown => break,
            }
        }
        Ok(())
    }
}
