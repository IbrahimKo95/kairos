//! Tests des cas d'usage avec des adaptateurs en mémoire : aucun disque, aucun OS.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use kairos_application::ports::*;
use kairos_application::{AppError, Kairos, KairosDeps};
use kairos_domain::*;

// ---------------------------------------------------------------- faux adaptateurs

#[derive(Default)]
struct FakeClock(AtomicI64);
impl FakeClock {
    fn set_ms(&self, ms: i64) {
        self.0.store(ms * 1000, Ordering::SeqCst);
    }
}
impl Clock for FakeClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_micros(self.0.load(Ordering::SeqCst))
    }
    fn unix_millis(&self) -> i64 {
        1_764_000_000_000 + self.0.load(Ordering::SeqCst) / 1000
    }
}

#[derive(Default)]
struct Mem {
    sessions: Mutex<Vec<Session>>,
    games: Mutex<Vec<Game>>,
    clips: Mutex<Vec<Clip>>,
    events: Mutex<Vec<(SessionId, GameEvent)>>,
    inputs: Mutex<Vec<(SessionId, InputEvent)>>,
}

impl GameCatalog for Mem {
    fn upsert(&self, game: &Game) -> PortResult<()> {
        let mut games = self.games.lock().unwrap();
        match games.iter_mut().find(|g| g.id == game.id) {
            Some(known) => {
                let icon = game.icon_png.clone().or_else(|| known.icon_png.take());
                *known = Game {
                    icon_png: icon,
                    ..game.clone()
                };
            }
            None => games.push(game.clone()),
        }
        Ok(())
    }
    fn list(&self) -> PortResult<Vec<Game>> {
        Ok(self.games.lock().unwrap().clone())
    }
}

impl SessionRepository for Mem {
    fn create(&self, s: NewSession) -> PortResult<Session> {
        let mut v = self.sessions.lock().unwrap();
        let session = Session {
            id: SessionId(v.len() as i64 + 1),
            game: s.game,
            started_at: s.started_at,
            started_at_unix_ms: s.started_at_unix_ms,
            ended_at: None,
        };
        v.push(session.clone());
        Ok(session)
    }
    fn end(&self, id: SessionId, at: Timestamp) -> PortResult<()> {
        for s in self
            .sessions
            .lock()
            .unwrap()
            .iter_mut()
            .filter(|s| s.id == id)
        {
            s.ended_at = Some(at);
        }
        Ok(())
    }
    fn close_unfinished(&self) -> PortResult<u64> {
        let mut n = 0;
        for s in self.sessions.lock().unwrap().iter_mut() {
            if s.ended_at.is_none() {
                s.ended_at = Some(s.started_at);
                n += 1;
            }
        }
        Ok(n)
    }
    fn get(&self, id: SessionId) -> PortResult<Option<Session>> {
        Ok(self
            .sessions
            .lock()
            .unwrap()
            .iter()
            .find(|s| s.id == id)
            .cloned())
    }
    fn recent(&self, limit: u32) -> PortResult<Vec<Session>> {
        Ok(self
            .sessions
            .lock()
            .unwrap()
            .iter()
            .rev()
            .take(limit as usize)
            .cloned()
            .collect())
    }
}

impl ClipRepository for Mem {
    fn insert(&self, c: NewClip) -> PortResult<Clip> {
        let mut v = self.clips.lock().unwrap();
        let clip = Clip::from_new(ClipId(v.len() as i64 + 1), c);
        v.push(clip.clone());
        Ok(clip)
    }
    fn get(&self, id: ClipId) -> PortResult<Option<Clip>> {
        Ok(self
            .clips
            .lock()
            .unwrap()
            .iter()
            .find(|c| c.id == id)
            .cloned())
    }
    fn list(&self, q: &ClipQuery) -> PortResult<Vec<Clip>> {
        Ok(self
            .clips
            .lock()
            .unwrap()
            .iter()
            .rev()
            .take(q.limit as usize)
            .cloned()
            .collect())
    }
    fn rename(&self, id: ClipId, title: &str) -> PortResult<bool> {
        let mut v = self.clips.lock().unwrap();
        Ok(v.iter_mut()
            .find(|c| c.id == id)
            .map(|c| c.title = title.into())
            .is_some())
    }
    fn delete(&self, id: ClipId) -> PortResult<bool> {
        let mut v = self.clips.lock().unwrap();
        let before = v.len();
        v.retain(|c| c.id != id);
        Ok(v.len() != before)
    }
}

impl EventRepository for Mem {
    fn append(&self, s: SessionId, e: &[GameEvent]) -> PortResult<()> {
        self.events
            .lock()
            .unwrap()
            .extend(e.iter().cloned().map(|e| (s, e)));
        Ok(())
    }
    fn between(&self, s: SessionId, from: Timestamp, to: Timestamp) -> PortResult<Vec<GameEvent>> {
        Ok(self
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(id, e)| *id == s && e.at >= from && e.at <= to)
            .map(|(_, e)| e.clone())
            .collect())
    }
}

impl InputLog for Mem {
    fn append(&self, s: SessionId, e: &[InputEvent]) -> PortResult<()> {
        self.inputs
            .lock()
            .unwrap()
            .extend(e.iter().map(|e| (s, *e)));
        Ok(())
    }
    fn between(&self, s: SessionId, from: Timestamp, to: Timestamp) -> PortResult<Vec<InputEvent>> {
        Ok(self
            .inputs
            .lock()
            .unwrap()
            .iter()
            .filter(|(id, e)| *id == s && e.at >= from && e.at <= to)
            .map(|(_, e)| *e)
            .collect())
    }
}

#[derive(Default)]
struct FakeFiles {
    fail_mux: AtomicBool,
    written: Mutex<Vec<PathBuf>>,
    removed: Mutex<Vec<PathBuf>>,
    notified: Mutex<Vec<String>>,
    streams: Arc<Mutex<StreamLog>>,
}

/// Ce qu'ont reçu les faux enregistrements de parties.
#[derive(Default, Debug)]
struct StreamLog {
    opened: usize,
    packets: Vec<(TrackId, bool, Timestamp)>,
    finished: usize,
    aborted: usize,
}
struct FakeStream(Arc<Mutex<StreamLog>>);
impl StreamWriter for FakeStream {
    fn push(&mut self, p: EncodedPacket) {
        self.0
            .lock()
            .unwrap()
            .packets
            .push((p.track, p.keyframe, p.dts));
    }
    fn finish(self: Box<Self>) -> PortResult<u64> {
        let mut log = self.0.lock().unwrap();
        log.finished += 1;
        Ok(log.packets.len() as u64 * 1000)
    }
    fn abort(self: Box<Self>) {
        self.0.lock().unwrap().aborted += 1;
    }
}
impl StreamMuxer for FakeFiles {
    fn open(&self, _: &MediaLayout, _: &Path) -> PortResult<Box<dyn StreamWriter>> {
        self.streams.lock().unwrap().opened += 1;
        Ok(Box::new(FakeStream(self.streams.clone())))
    }
}
impl ClipMuxer for FakeFiles {
    fn write(&self, _: &MediaLayout, s: &Snapshot, dest: &Path) -> PortResult<u64> {
        if self.fail_mux.load(Ordering::SeqCst) {
            return Err(PortError::new(PortErrorKind::Storage, "disque plein"));
        }
        self.written.lock().unwrap().push(dest.to_path_buf());
        Ok(s.video.iter().map(|p| p.size() as u64).sum())
    }
}
impl ClipStorage for FakeFiles {
    fn path_for(&self, _: Option<&GameId>, ms: i64, _: &str) -> PortResult<PathBuf> {
        Ok(PathBuf::from(format!("/clips/{ms}.mp4")))
    }
    fn remove(&self, p: &Path) -> PortResult<()> {
        self.removed.lock().unwrap().push(p.to_path_buf());
        Ok(())
    }
}
impl ClipNotifier for FakeFiles {
    fn clip_saved(&self, c: &Clip) {
        self.notified.lock().unwrap().push(c.title.clone());
    }
}

// ---------------------------------------------------------------- outillage

struct Harness {
    app: Kairos,
    clock: Arc<FakeClock>,
    mem: Arc<Mem>,
    files: Arc<FakeFiles>,
}

fn harness() -> Harness {
    let clock = Arc::new(FakeClock::default());
    let mem = Arc::new(Mem::default());
    let files = Arc::new(FakeFiles::default());
    let deps = KairosDeps {
        clock: clock.clone(),
        sessions: mem.clone(),
        games: mem.clone(),
        clips: mem.clone(),
        events: mem.clone(),
        inputs: mem.clone(),
        storage: files.clone(),
        muxer: files.clone(),
        streams: files.clone(),
        notifier: files.clone(),
    };
    let app = Kairos::new(
        deps,
        ReplayLimits::new(Span::from_secs(120), 512 * 1024 * 1024).unwrap(),
        AutoClipPolicy::default(),
        Span::from_secs(30),
    );
    app.media_ready(MediaLayout {
        video: VideoFormat {
            codec: VideoCodec::H264,
            width: 1920,
            height: 1080,
            fps: 60,
        },
        audio: vec![],
    });
    Harness {
        app,
        clock,
        mem,
        files,
    }
}

/// Envoie `secs` secondes de vidéo à 60 i/s (une image clé par seconde) et avance l'horloge.
fn feed(h: &Harness, from_s: i64, secs: i64) {
    let sink = h.app.packet_sink();
    for i in (from_s * 60)..((from_s + secs) * 60) {
        let t = Timestamp::from_micros(i * 16_667);
        sink.on_packet(EncodedPacket {
            track: TrackId::Video,
            pts: t,
            dts: t,
            duration: Span::from_micros(16_667),
            keyframe: i % 60 == 0,
            data: Arc::from(vec![0u8; 1000]),
        });
    }
    h.clock.set_ms((from_s + secs) * 1000);
}

fn kill(at_s: i64, streak: u8) -> GameEvent {
    GameEvent {
        at: Timestamp::from_millis(at_s * 1000),
        kind: GameEventKind::Kill { streak },
        source: EventSource::Vision,
    }
}

// ---------------------------------------------------------------- tests

#[test]
fn saving_without_session_is_refused() {
    let h = harness();
    feed(&h, 0, 5);
    let err = h
        .app
        .save_clip(None, ClipTrigger::Hotkey, None)
        .unwrap_err();
    assert!(matches!(err, AppError::NoActiveSession));
}

#[test]
fn hotkey_clip_is_titled_from_its_events_and_persisted() {
    let h = harness();
    h.app.start_session(Some(GameId::new("valorant"))).unwrap();
    feed(&h, 0, 40);
    h.app.record_events(&[kill(30, 1), kill(33, 2)]).unwrap();

    let clip = h
        .app
        .save_clip(Some(Span::from_secs(20)), ClipTrigger::Hotkey, None)
        .unwrap();

    assert_eq!(clip.title, "Double kill");
    assert!(clip.duration() >= Span::from_secs(20));
    assert_eq!(clip.game, Some(GameId::new("valorant")));
    assert_eq!(h.files.notified.lock().unwrap().as_slice(), ["Double kill"]);
    assert_eq!(h.mem.clips.lock().unwrap().len(), 1);
}

#[test]
fn failed_write_leaves_no_clip_and_no_file() {
    let h = harness();
    h.app.start_session(None).unwrap();
    feed(&h, 0, 10);
    h.files.fail_mux.store(true, Ordering::SeqCst);

    assert!(h.app.save_clip(None, ClipTrigger::Hotkey, None).is_err());
    assert!(h.mem.clips.lock().unwrap().is_empty());
    assert_eq!(h.files.removed.lock().unwrap().len(), 1);
}

#[test]
fn streak_produces_a_single_auto_clip_after_the_action() {
    let h = harness();
    h.app.start_session(Some(GameId::new("valorant"))).unwrap();
    feed(&h, 0, 50);
    h.app
        .record_events(&[kill(40, 1), kill(42, 2), kill(45, 3)])
        .unwrap();
    h.app.record_events(&[kill(48, 4)]).unwrap();

    // Avant la fin du délai : rien n'est écrit.
    h.clock.set_ms(50_000);
    assert!(h.app.tick().unwrap().is_none());

    // Après (48 s + 5 s) : un seul clip, nommé d'après le meilleur événement.
    feed(&h, 50, 5);
    let clip = h.app.tick().unwrap().expect("clip automatique attendu");
    assert_eq!(clip.title, "Quadra kill");
    assert_eq!(
        clip.trigger,
        ClipTrigger::Auto(GameEventKind::Kill { streak: 4 })
    );
    assert!(
        h.app.tick().unwrap().is_none(),
        "jamais deux fois le même moment"
    );
}

#[test]
fn timeline_positions_events_and_inputs_from_clip_start() {
    let h = harness();
    h.app.start_session(None).unwrap();
    feed(&h, 0, 30);
    h.app.record_events(&[kill(25, 1)]).unwrap();
    h.app
        .record_inputs(&[InputEvent {
            at: Timestamp::from_millis(26_000),
            key: InputKey::Keyboard(0x51),
            action: InputAction::Down,
        }])
        .unwrap();
    let clip = h
        .app
        .save_clip(Some(Span::from_secs(10)), ClipTrigger::Hotkey, None)
        .unwrap();

    let tl = h.app.clip_timeline(clip.id).unwrap();
    assert_eq!(tl.events.len(), 1);
    assert_eq!(
        tl.events[0].offset,
        Timestamp::from_millis(25_000).since(clip.start)
    );
    assert_eq!(tl.inputs.len(), 1);
}

#[test]
fn ending_a_session_cancels_a_pending_auto_clip() {
    let h = harness();
    h.app.start_session(None).unwrap();
    feed(&h, 0, 20);
    assert!(h.app.record_events(&[kill(18, 3)]).unwrap().is_some());
    h.app.end_session().unwrap();
    assert!(!h.app.status().auto_clip_pending);
}

#[test]
fn rename_rejects_empty_titles() {
    let h = harness();
    h.app.start_session(None).unwrap();
    feed(&h, 0, 10);
    let clip = h.app.save_clip(None, ClipTrigger::Hotkey, None).unwrap();
    assert!(h.app.rename_clip(clip.id, "   ").is_err());
    assert_eq!(
        h.app.rename_clip(clip.id, "Mon ace").unwrap().title,
        "Mon ace"
    );
}

#[test]
fn a_session_left_open_by_a_crash_is_closed_at_the_next_start() {
    let h = harness();
    h.app.start_session(None).unwrap();
    // Le moteur « plante » : un nouveau moteur repart sur la même base.
    let after = Kairos::new(
        KairosDeps {
            clock: h.clock.clone(),
            sessions: h.mem.clone(),
            games: h.mem.clone(),
            clips: h.mem.clone(),
            events: h.mem.clone(),
            inputs: h.mem.clone(),
            storage: h.files.clone(),
            muxer: h.files.clone(),
            streams: h.files.clone(),
            notifier: h.files.clone(),
        },
        ReplayLimits::new(Span::from_secs(120), 512 * 1024 * 1024).unwrap(),
        AutoClipPolicy::default(),
        Span::from_secs(30),
    );
    after.start_session(None).unwrap();
    let sessions = h.mem.sessions.lock().unwrap();
    assert!(sessions[0].ended_at.is_some());
    assert!(sessions[1].ended_at.is_none());
}

fn elden_ring() -> Game {
    Game {
        id: GameId::new("Elden Ring"),
        name: "Elden Ring".into(),
        icon_png: Some(vec![1, 2, 3]),
        last_seen_unix_ms: 10,
    }
}

#[test]
fn a_detected_game_gets_its_own_session_until_it_closes() {
    let h = harness();
    h.app.start_session(None).unwrap();

    let opened = h.app.game_started(&elden_ring()).unwrap().unwrap();
    assert_eq!(opened.game, Some(GameId::new("elden_ring")));
    // Revu au premier plan : même partie.
    assert!(h.app.game_started(&elden_ring()).unwrap().is_none());
    // Un autre jeu qui se ferme ne touche pas à la partie en cours.
    let cs2 = Game {
        id: GameId::new("cs2"),
        name: "Counter-Strike 2".into(),
        icon_png: None,
        last_seen_unix_ms: 12,
    };
    assert!(h.app.game_stopped(&cs2).unwrap().is_none());

    // Fin de partie : heure de fin retenue, l'icône déjà connue reste.
    let ended = Game {
        icon_png: None,
        last_seen_unix_ms: 20,
        ..elden_ring()
    };
    let after = h.app.game_stopped(&ended).unwrap().unwrap();
    assert_eq!(after.game, None);
    let sessions = h.mem.sessions.lock().unwrap();
    assert_eq!(sessions.len(), 3);
    assert!(sessions[0].ended_at.is_some() && sessions[1].ended_at.is_some());
    drop(sessions);

    let games = h.app.games().unwrap();
    let elden = games.iter().find(|g| g.id == ended.id).unwrap();
    assert_eq!(elden.icon_png, Some(vec![1, 2, 3]));
    assert_eq!(elden.last_seen_unix_ms, 20);
}

fn elden_ring_closed() -> Game {
    Game {
        last_seen_unix_ms: 99,
        ..elden_ring()
    }
}

fn matches(h: &Harness) -> Vec<Clip> {
    h.mem
        .clips
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.trigger == ClipTrigger::Match)
        .cloned()
        .collect()
}

#[test]
fn a_chosen_game_is_recorded_whole_from_launch_to_close() {
    let h = harness();
    h.app.start_session(None).unwrap();
    h.app.set_match_games([GameId::new("elden_ring")]);
    feed(&h, 0, 3);
    assert_eq!(h.files.streams.lock().unwrap().opened, 0, "hors jeu : rien");

    h.app.game_started(&elden_ring()).unwrap();
    assert!(h.app.status().match_recording);
    // Le jeu est reconnu en pleine seconde : on attend l'image clé suivante.
    let sink = h.app.packet_sink();
    let t = Timestamp::from_micros(3_500_000);
    sink.on_packet(EncodedPacket {
        track: TrackId::Video,
        pts: t,
        dts: t,
        duration: Span::from_micros(16_667),
        keyframe: false,
        data: Arc::from(vec![0u8; 10]),
    });
    feed(&h, 4, 40);
    h.app.game_stopped(&elden_ring_closed()).unwrap();
    assert!(!h.app.status().match_recording);

    let log = h.files.streams.lock().unwrap();
    assert_eq!((log.opened, log.finished, log.aborted), (1, 1, 0));
    assert_eq!(log.packets.len(), 40 * 60);
    assert!(log.packets[0].1, "commence par une image clé");
    drop(log);
    let kept = matches(&h);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].title, "Partie complète");
    assert_eq!(kept[0].game, Some(GameId::new("elden_ring")));
    assert_eq!(kept[0].duration().as_millis() / 1000, 40);
}

#[test]
fn other_games_and_short_launches_are_not_kept() {
    let h = harness();
    h.app.start_session(None).unwrap();
    h.app.set_match_games([GameId::new("cs2")]);
    h.app.game_started(&elden_ring()).unwrap();
    feed(&h, 0, 30);
    h.app.game_stopped(&elden_ring_closed()).unwrap();
    assert_eq!(h.files.streams.lock().unwrap().opened, 0);

    // Jeu choisi, ouvert puis refermé tout de suite : pas une partie.
    h.app.set_match_games([GameId::new("elden_ring")]);
    h.app.game_started(&elden_ring()).unwrap();
    feed(&h, 30, 5);
    h.app.game_stopped(&elden_ring_closed()).unwrap();
    let log = h.files.streams.lock().unwrap();
    assert_eq!((log.opened, log.finished, log.aborted), (1, 0, 1));
    drop(log);
    assert!(matches(&h).is_empty());
}

#[test]
fn choosing_a_game_mid_match_records_from_now_and_unchoosing_keeps_it() {
    let h = harness();
    h.app.start_session(None).unwrap();
    h.app.game_started(&elden_ring()).unwrap();
    feed(&h, 0, 10);
    h.app.set_match_games([GameId::new("elden_ring")]);
    assert!(h.app.status().match_recording);
    feed(&h, 10, 25);
    h.app.set_match_games([]);
    assert!(!h.app.status().match_recording);
    let kept = matches(&h);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].duration().as_millis() / 1000, 25);
}

#[test]
fn stopping_the_engine_keeps_the_match_in_progress() {
    let h = harness();
    h.app.set_match_games([GameId::new("elden_ring")]);
    h.app
        .start_session(Some(GameId::new("elden_ring")))
        .unwrap();
    feed(&h, 0, 30);
    h.app.end_session().unwrap();
    assert_eq!(matches(&h).len(), 1);
}
