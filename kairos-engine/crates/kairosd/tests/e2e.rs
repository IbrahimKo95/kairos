//! Bout en bout : lance le vrai binaire `kairosd` sur un flux de test, lui parle par l'IPC
//! comme le fera l'interface, et vérifie les clips produits avec ffprobe.
//! Ignoré (avec un message) si ffmpeg est absent. Socket local sous Unix, named pipe sous Windows.
#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

#[cfg(unix)]
type Stream = std::os::unix::net::UnixStream;
#[cfg(windows)]
type Stream = std::fs::File;

#[cfg(unix)]
fn open(endpoint: &str) -> std::io::Result<Stream> {
    let s = Stream::connect(endpoint)?;
    s.set_read_timeout(Some(Duration::from_secs(15)))?;
    Ok(s)
}

/// Côté client, un named pipe s'ouvre comme un fichier. Pas de délai de lecture possible
/// sur ce type de handle : un démon muet ferait attendre le test au lieu de le faire échouer.
#[cfg(windows)]
fn open(endpoint: &str) -> std::io::Result<Stream> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(endpoint)
}

struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Client {
    reader: BufReader<Stream>,
    writer: Stream,
    next_id: u64,
    pushes: Vec<Value>,
}

impl Client {
    fn connect(endpoint: &str) -> Self {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(s) = open(endpoint) {
                return Self {
                    reader: BufReader::new(s.try_clone().unwrap()),
                    writer: s,
                    next_id: 1,
                    pushes: vec![],
                };
            }
            assert!(
                Instant::now() < deadline,
                "le démon n'a pas ouvert son canal IPC"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let mut msg = json!({ "id": id, "method": method });
        if !params.is_null() {
            msg["params"] = params;
        }
        writeln!(self.writer, "{msg}").unwrap();
        loop {
            let v = self.read();
            if v.get("event").is_some() {
                self.pushes.push(v);
                continue;
            }
            assert_eq!(v["id"], id);
            return v;
        }
    }

    fn wait_push(&mut self) -> Value {
        if let Some(p) = self.pushes.pop() {
            return p;
        }
        self.read()
    }
}

fn ffmpeg(args: &[&str], out: &Path) {
    let ok = Command::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args(args)
        .arg(out)
        .status()
        .unwrap()
        .success();
    assert!(ok);
}

fn probe_streams(path: &Path) -> String {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_name",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn daemon_records_saves_and_auto_clips_over_ipc() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("ffmpeg absent : test ignoré");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("in.h264");
    let audio = dir.path().join("in.aac");
    ffmpeg(
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=640x360:rate=30",
            "-t",
            "4",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-g",
            "30",
            "-bf",
            "0",
            "-x264-params",
            "aud=1",
            "-f",
            "h264",
        ],
        &video,
    );
    ffmpeg(
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000",
            "-ac",
            "2",
            "-t",
            "4",
            "-c:a",
            "aac",
            "-f",
            "adts",
        ],
        &audio,
    );

    let ipc_name = format!("kairos-test-{}", std::process::id());
    let clips_dir = dir.path().join("clips");
    let mut daemon = Daemon(
        Command::new(env!("CARGO_BIN_EXE_kairosd"))
            .arg("--data-dir")
            .arg(dir.path().join("data"))
            .arg("--clips-dir")
            .arg(&clips_dir)
            .args([
                "--ipc-name",
                &ipc_name,
                "--game",
                "valorant",
                "--dev-size",
                "640x360",
                "--dev-fps",
                "30",
            ])
            .arg("--dev-video")
            .arg(&video)
            .arg("--dev-audio")
            .arg(&audio)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let mut c = Client::connect(&kairos_ipc::endpoint_for(&ipc_name));

    let hello = c.call("hello", Value::Null);
    assert_eq!(hello["ok"]["protocol"], 1);
    // L'interface s'en sert pour attendre la fin du processus avant de le relancer.
    assert_eq!(hello["ok"]["pid"], daemon.0.id(), "{hello}");

    // Laisse le buffer se remplir un peu.
    std::thread::sleep(Duration::from_secs(3));
    let status = c.call("status", Value::Null);
    assert_eq!(status["ok"]["resolution"], "640x360");
    assert!(
        status["ok"]["buffer_available_ms"].as_u64().unwrap() >= 1_500,
        "{status}"
    );
    assert_eq!(status["ok"]["session"]["game"], "valorant");

    // Clip manuel, titré d'après les événements reçus.
    c.call(
        "events.record",
        json!({ "events": [{ "kind": "kill", "streak": 1 }, { "kind": "kill", "streak": 2 }] }),
    );
    let saved = c.call("clip.save", json!({ "seconds": 2 }));
    let clip = &saved["ok"];
    assert_eq!(clip["title"], "Double kill", "{saved}");
    let path = Path::new(clip["path"].as_str().unwrap()).to_path_buf();
    assert!(path.starts_with(&clips_dir) && path.exists());
    assert_eq!(
        probe_streams(&path).lines().collect::<Vec<_>>(),
        ["h264", "aac"]
    );
    assert_eq!(c.wait_push()["event"], "clip_saved");

    let timeline = c.call("clip.timeline", json!({ "id": clip["id"] }));
    assert_eq!(
        timeline["ok"]["events"].as_array().unwrap().len(),
        2,
        "{timeline}"
    );

    // Auto-clip : un triple kill déclenche un clip une seconde plus tard.
    c.call(
        "autoclip.set",
        json!({ "enabled": true, "min_streak": 3, "on_objectives": false,
        "pre_roll_seconds": 2, "post_roll_seconds": 1, "max_length_seconds": 30 }),
    );
    let r = c.call(
        "events.record",
        json!({ "events": [{ "kind": "kill", "streak": 3 }] }),
    );
    assert_eq!(r["ok"]["auto_clip_pending"], true);
    let push = c.wait_push();
    assert_eq!(push["event"], "clip_saved");
    assert_eq!(push["data"]["trigger"], "auto");
    assert_eq!(push["data"]["title"], "Triple kill");

    // Jeu imposé par `--game` : rien n'est reconnu, le catalogue reste vide.
    assert_eq!(c.call("games.list", Value::Null)["ok"], json!([]));

    let list = c.call("clips.list", json!({ "game": "valorant" }));
    assert_eq!(list["ok"].as_array().unwrap().len(), 2);

    // Réglages : lus, refusés s'ils sont faux, écrits dans kairos.toml sinon.
    let got = c.call("config.get", Value::Null);
    let mut config = got["ok"]["config"].clone();
    assert_eq!(got["ok"]["restart_required"], false, "{got}");
    assert_eq!(config["buffer"]["seconds"], 120);
    config["video"]["fps"] = json!(0);
    let refused = c.call("config.set", json!({ "config": config }));
    assert_eq!(refused["error"]["code"], "invalid", "{refused}");
    config["video"]["fps"] = json!(30);
    config["auto_clip"]["min_streak"] = json!(2);
    let saved = c.call("config.set", json!({ "config": config }));
    assert_eq!(saved["ok"]["restart_required"], true, "{saved}");
    let file = std::fs::read_to_string(dir.path().join("data").join("kairos.toml")).unwrap();
    assert!(file.contains("fps = 30"), "{file}");
    // L'auto-clip, lui, s'applique tout de suite.
    assert_eq!(c.call("autoclip.get", Value::Null)["ok"]["min_streak"], 2);

    // Erreurs : codes stables pour l'interface.
    let err = c.call("clip.rename", json!({ "id": 999, "title": "x" }));
    assert_eq!(err["error"]["code"], "clip_not_found");
    writeln!(c.writer, "pas du json").unwrap();
    assert_eq!(c.read()["error"]["code"], "invalid_request");

    // Arrêt demandé par l'interface : réponse, puis fin propre du processus.
    assert_eq!(
        c.call("engine.shutdown", Value::Null)["ok"]["stopping"],
        true
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let code = loop {
        if let Some(code) = daemon.0.try_wait().unwrap() {
            break code;
        }
        assert!(Instant::now() < deadline, "le démon ne s'est pas arrêté");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(code.success(), "{code}");
}
