//! Pont vers le moteur `kairosd` : une connexion au canal IPC local (named pipe sous
//! Windows), partagée par toute l'interface.
//!
//! - `ipc_call` envoie une requête JSON (une ligne) et attend la réponse de même `id`.
//! - Les notifications du moteur (`clip_saved`…) sont relayées en événements Tauri
//!   `kairos://push`, l'état de la connexion en `kairos://connection`.
//! - Moteur arrêté ou redémarré : nouvel essai toutes les secondes, sans bloquer l'interface.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{oneshot, Mutex};

use crate::files::KnownClips;

/// Nom du canal, le même que `kairosd` (`--ipc-name`), modifiable pour les tests.
fn ipc_name() -> String {
    std::env::var("KAIROS_IPC_NAME").unwrap_or_else(|_| "kairos".into())
}

/// Sauvegarder un long clip écrit des centaines de Mo : on laisse le temps.
const TIMEOUT: Duration = Duration::from_secs(60);
const RETRY: Duration = Duration::from_secs(1);

type Writer = Box<dyn AsyncWrite + Send + Unpin>;
type Reply = Result<Value, BridgeError>;

#[derive(Default)]
pub struct Bridge {
    writer: Mutex<Option<Writer>>,
    pending: std::sync::Mutex<HashMap<u64, oneshot::Sender<Reply>>>,
    next_id: AtomicU64,
    pub(crate) connected: AtomicBool,
}

/// Erreur renvoyée à l'interface : mêmes codes que le moteur, plus `engine_offline` et
/// `timeout` côté pont.
#[derive(Debug, Clone, Serialize)]
pub struct BridgeError {
    pub code: String,
    pub message: String,
}

impl BridgeError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    fn offline() -> Self {
        Self::new("engine_offline", "le moteur Kairos ne tourne pas")
    }
}

impl Bridge {
    fn take_pending(&self, id: u64) -> Option<oneshot::Sender<Reply>> {
        self.pending.lock().ok()?.remove(&id)
    }

    fn fail_all_pending(&self) {
        if let Ok(mut pending) = self.pending.lock() {
            for (_, tx) in pending.drain() {
                let _ = tx.send(Err(BridgeError::offline()));
            }
        }
    }
}

/// Lance la boucle de connexion en tâche de fond.
pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            if let Ok(stream) = connect().await {
                run_connection(&app, stream).await;
            }
            tokio::time::sleep(RETRY).await;
        }
    });
}

#[cfg(windows)]
async fn connect() -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    let path = format!(r"\\.\pipe\{}", ipc_name());
    // Occupé (ERROR_PIPE_BUSY) ou absent : la boucle réessaiera.
    tokio::net::windows::named_pipe::ClientOptions::new().open(path)
}

#[cfg(unix)]
async fn connect() -> std::io::Result<tokio::net::UnixStream> {
    let path = std::env::temp_dir().join(format!("{}.sock", ipc_name()));
    tokio::net::UnixStream::connect(path).await
}

async fn run_connection<S>(app: &AppHandle, stream: S)
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let bridge = app.state::<Bridge>();
    let (reader, writer) = tokio::io::split(stream);
    *bridge.writer.lock().await = Some(Box::new(writer));
    bridge.connected.store(true, Ordering::SeqCst);
    let _ = app.emit("kairos://connection", true);
    crate::engine::publish(app);

    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if let Some(event) = message.get("event").and_then(Value::as_str) {
            let data = message.get("data").cloned().unwrap_or(Value::Null);
            app.state::<KnownClips>().learn(app, &data);
            let _ = app.emit("kairos://push", json!({ "event": event, "data": data }));
            continue;
        }
        let Some(id) = message.get("id").and_then(Value::as_u64) else {
            continue;
        };
        let reply = match message.get("ok") {
            Some(ok) => Ok(ok.clone()),
            None => Err(engine_error(&message)),
        };
        if let Some(tx) = bridge.take_pending(id) {
            let _ = tx.send(reply);
        }
    }

    bridge.connected.store(false, Ordering::SeqCst);
    *bridge.writer.lock().await = None;
    bridge.fail_all_pending();
    let _ = app.emit("kairos://connection", false);
    crate::engine::publish(app);
}

fn engine_error(message: &Value) -> BridgeError {
    let error = message.get("error");
    let field = |name: &str| {
        error
            .and_then(|e| e.get(name))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    BridgeError {
        code: field("code"),
        message: field("message"),
    }
}

/// Appelle une méthode du moteur (`status`, `clips.list`…).
#[tauri::command]
pub async fn ipc_call(
    app: AppHandle,
    method: String,
    params: Option<Value>,
) -> Result<Value, BridgeError> {
    request(&app, &method, params).await
}

/// Envoie une requête au moteur et attend sa réponse (aussi utilisé côté Rust).
pub async fn request(app: &AppHandle, method: &str, params: Option<Value>) -> Reply {
    let bridge = app.state::<Bridge>();
    let id = bridge.next_id.fetch_add(1, Ordering::SeqCst) + 1;
    let mut request = json!({ "id": id, "method": method });
    if let Some(params) = params.filter(|p| !p.is_null()) {
        request["params"] = params;
    }
    let mut line = request.to_string().into_bytes();
    line.push(b'\n');

    let (tx, rx) = oneshot::channel();
    if let Ok(mut pending) = bridge.pending.lock() {
        pending.insert(id, tx);
    }
    {
        let mut writer = bridge.writer.lock().await;
        let sent = match writer.as_mut() {
            Some(w) => w.write_all(&line).await.is_ok() && w.flush().await.is_ok(),
            None => false,
        };
        if !sent {
            bridge.take_pending(id);
            return Err(BridgeError::offline());
        }
    }

    match tokio::time::timeout(TIMEOUT, rx).await {
        Ok(Ok(reply)) => {
            if let Ok(value) = &reply {
                app.state::<KnownClips>().learn(app, value);
            }
            reply
        }
        Ok(Err(_)) => Err(BridgeError::offline()),
        Err(_) => {
            bridge.take_pending(id);
            Err(BridgeError::new("timeout", "le moteur ne répond pas"))
        }
    }
}

/// État de la connexion au démarrage de l'interface (ensuite : `kairos://connection`).
#[tauri::command]
pub fn engine_connected(bridge: State<'_, Bridge>) -> bool {
    bridge.connected.load(Ordering::SeqCst)
}
