//! Reconnaître le jeu lancé, sous Windows : le programme au premier plan, son nom (lu dans
//! son exécutable) et son icône. Les règles (qu'est-ce qu'un jeu, quel nom garder) sont dans
//! [`crate::games`].
//!
//! Un thread regarde le premier plan toutes les 2 secondes (quelques appels système, rien de
//! mesurable en jeu). Un jeu est annoncé après deux regards concordants, puis suivi par son
//! processus : il est « fermé » quand le processus se termine, pas quand on change de fenêtre.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kairos_domain::Game;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetMonitorInfoW, GetObjectW, MonitorFromWindow, ReleaseDC,
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
};

use crate::games::{identify, looks_like_game, Foreground};

const LOOK_EVERY: Duration = Duration::from_secs(2);
const ICON_SIZE: i32 = 256;
/// Code de sortie d'un processus encore en vie.
const STILL_ACTIVE: u32 = 259;

/// Exécutable du jeu en cours (ex. `eldenring.exe`), pour que la piste audio « Jeu » suive
/// n'importe quel jeu reconnu. Un seul écrivain : le thread de [`GameWatcher`].
static CURRENT_EXE: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn current_game_exe() -> Option<String> {
    CURRENT_EXE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

fn set_current_exe(exe: Option<String>) {
    *CURRENT_EXE.lock().unwrap_or_else(PoisonError::into_inner) = exe;
}

/// Changement annoncé par [`GameWatcher`].
#[derive(Debug, Clone)]
pub enum GameChange {
    /// Un jeu est au premier plan (nom et icône lus sur le PC).
    Started(Game),
    /// Le processus du jeu s'est terminé (`last_seen_unix_ms` : l'heure de fin, sans icône).
    Stopped(Game),
}

/// Regarde le premier plan et annonce les jeux lancés et fermés. Arrêté à la destruction.
pub struct GameWatcher {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl GameWatcher {
    /// # Errors
    /// Thread impossible à créer.
    pub fn start(on_change: impl Fn(GameChange) + Send + 'static) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::Builder::new()
            .name("kairos-games".into())
            .spawn(move || watch(&flag, &on_change))?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl std::fmt::Debug for GameWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GameWatcher")
    }
}

impl Drop for GameWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        set_current_exe(None);
    }
}

/// Jeu suivi : son processus reste ouvert pour savoir quand il se termine.
struct Tracked {
    /// Sans icône : seulement pour annoncer la fin.
    game: Game,
    exe_path: String,
    process: OwnedHandle,
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY : handle obtenu par OpenProcess, fermé une seule fois ici.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn watch(stop: &AtomicBool, on_change: &dyn Fn(GameChange)) {
    // SAFETY : COM initialisé pour ce thread (icônes par le Shell), libéré à la fin.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let mut tracked: Option<Tracked> = None;
    // Candidat vu une fois : il faut le revoir au regard suivant.
    let mut pending: Option<String> = None;

    while !stop.load(Ordering::Relaxed) {
        if let Some(t) = &tracked {
            if !alive(&t.process) {
                tracing::info!(jeu = t.game.id.as_str(), "jeu fermé");
                on_change(GameChange::Stopped(Game {
                    last_seen_unix_ms: unix_ms(),
                    ..t.game.clone()
                }));
                set_current_exe(None);
                tracked = None;
            }
        }

        match foreground() {
            Some((fg, pid)) if looks_like_game(&fg) => {
                let same_as_tracked = tracked.as_ref().is_some_and(|t| t.exe_path == fg.exe_path);
                if same_as_tracked {
                    pending = None;
                } else if pending.as_deref() == Some(fg.exe_path.as_str()) {
                    pending = None;
                    if let Some(next) = announce(&fg.exe_path, pid, on_change) {
                        tracked = Some(next);
                    }
                } else {
                    pending = Some(fg.exe_path);
                }
            }
            _ => pending = None,
        }
        sleep_unless_stopped(stop, LOOK_EVERY);
    }
    if com {
        // SAFETY : appairé avec le CoInitializeEx réussi de ce thread.
        unsafe { CoUninitialize() };
    }
}

fn sleep_unless_stopped(stop: &AtomicBool, total: Duration) {
    let step = Duration::from_millis(100);
    let mut waited = Duration::ZERO;
    while waited < total && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(step);
        waited += step;
    }
}

fn announce(exe_path: &str, pid: u32, on_change: &dyn Fn(GameChange)) -> Option<Tracked> {
    // SAFETY : simple demande de handle ; un échec (processus fini, protégé) est géré.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let process = OwnedHandle(process);
    let (product, description) = version_names(exe_path);
    let (id, name) = identify(exe_path, product.as_deref(), description.as_deref());
    let icon_png = icon_png(exe_path);
    tracing::info!(jeu = id.as_str(), nom = %name, icone = icon_png.is_some(), "jeu reconnu");
    let file = exe_path.rsplit('\\').next().unwrap_or(exe_path).to_owned();
    set_current_exe(Some(file));
    let game = Game {
        id,
        name,
        icon_png: None,
        last_seen_unix_ms: unix_ms(),
    };
    on_change(GameChange::Started(Game {
        icon_png,
        ..game.clone()
    }));
    Some(Tracked {
        game,
        exe_path: exe_path.to_owned(),
        process,
    })
}

fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn alive(process: &OwnedHandle) -> bool {
    let mut code = 0u32;
    // SAFETY : handle valide tant que `process` vit ; `code` est une variable locale.
    unsafe { GetExitCodeProcess(process.0, &mut code) }.is_ok() && code == STILL_ACTIVE
}

/// Fenêtre au premier plan : exécutable, plein écran, part de l'écran couverte, pid.
fn foreground() -> Option<(Foreground, u32)> {
    // SAFETY : appels de lecture sur la fenêtre au premier plan ; les structures de sortie sont
    // des variables locales initialisées (dont `cbSize`), le handle de processus est fermé.
    unsafe {
        let hwnd: HWND = GetForegroundWindow();
        if hwnd.is_invalid() || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return None;
        }
        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect).ok()?;
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: u32::try_from(std::mem::size_of::<MONITORINFO>()).unwrap_or(0),
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let screen = info.rcMonitor;
        let fullscreen = rect.left <= screen.left
            && rect.top <= screen.top
            && rect.right >= screen.right
            && rect.bottom >= screen.bottom;
        let area =
            |r: &RECT| f64::from((r.right - r.left).max(0)) * f64::from((r.bottom - r.top).max(0));
        let visible = RECT {
            left: rect.left.max(screen.left),
            top: rect.top.max(screen.top),
            right: rect.right.min(screen.right),
            bottom: rect.bottom.min(screen.bottom),
        };
        #[allow(clippy::cast_possible_truncation)]
        let coverage = (area(&visible) / area(&screen).max(1.0)) as f32;

        let process = OwnedHandle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let mut buf = [0u16; 1024];
        let mut len = u32::try_from(buf.len()).unwrap_or(0);
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .ok()?;
        let exe_path = String::from_utf16_lossy(&buf[..usize::try_from(len).unwrap_or(0)]);
        Some((
            Foreground {
                exe_path,
                fullscreen,
                coverage,
            },
            pid,
        ))
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Nom du produit et description lus dans les informations de version de l'exécutable.
fn version_names(exe_path: &str) -> (Option<String>, Option<String>) {
    let path = wide(exe_path);
    // SAFETY : le bloc de version est copié dans `data`, qui vit pendant toutes les lectures ;
    // VerQueryValueW renvoie des pointeurs dans ce bloc, lus aussitôt dans les longueurs données.
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(path.as_ptr()), None);
        if size == 0 {
            return (None, None);
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(PCWSTR(path.as_ptr()), None, size, data.as_mut_ptr().cast()).is_err()
        {
            return (None, None);
        }
        let block = data.as_ptr().cast();

        // Langue et page de code du premier jeu de chaînes.
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        let key = wide("\\VarFileInfo\\Translation");
        let lang = if VerQueryValueW(block, PCWSTR(key.as_ptr()), &mut ptr, &mut len).as_bool()
            && len >= 4
        {
            let pair = ptr.cast::<u16>();
            format!("{:04x}{:04x}", *pair, *pair.add(1))
        } else {
            "040904b0".to_owned()
        };
        let read = |field: &str| -> Option<String> {
            let key = wide(&format!("\\StringFileInfo\\{lang}\\{field}"));
            let mut ptr = std::ptr::null_mut();
            let mut len = 0u32;
            if !VerQueryValueW(block, PCWSTR(key.as_ptr()), &mut ptr, &mut len).as_bool()
                || len == 0
            {
                return None;
            }
            let chars = std::slice::from_raw_parts(ptr.cast::<u16>(), len as usize);
            let end = chars.iter().position(|&c| c == 0).unwrap_or(chars.len());
            let text = String::from_utf16_lossy(&chars[..end]).trim().to_owned();
            (!text.is_empty()).then_some(text)
        };
        (read("ProductName"), read("FileDescription"))
    }
}

/// Icône de l'exécutable en PNG (256 px au plus), telle que l'Explorateur l'affiche.
fn icon_png(exe_path: &str) -> Option<Vec<u8>> {
    let path = wide(exe_path);
    // SAFETY : l'image renvoyée par le Shell est lue par GetDIBits dans un tampon de la taille
    // annoncée par GetObjectW, puis libérée ; le DC de l'écran est rendu.
    let (width, height, mut pixels) = unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None).ok()?;
        let bitmap = factory
            .GetImage(
                SIZE {
                    cx: ICON_SIZE,
                    cy: ICON_SIZE,
                },
                SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        let object = HGDIOBJ(bitmap.0);
        let mut info = BITMAP::default();
        let read = GetObjectW(
            object,
            i32::try_from(std::mem::size_of::<BITMAP>()).unwrap_or(0),
            Some((&raw mut info).cast()),
        );
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        let mut pixels = vec![0u8; usize::try_from(w * h * 4).unwrap_or(0)];
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: u32::try_from(std::mem::size_of::<BITMAPINFOHEADER>()).unwrap_or(0),
                biWidth: w,
                biHeight: -h, // de haut en bas
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = GetDC(None);
        let lines = if read > 0 && w > 0 && h > 0 {
            GetDIBits(
                dc,
                bitmap,
                0,
                u32::try_from(h).unwrap_or(0),
                Some(pixels.as_mut_ptr().cast()),
                &mut header,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };
        ReleaseDC(None, dc);
        let _ = DeleteObject(object);
        if lines <= 0 {
            return None;
        }
        (u32::try_from(w).ok()?, u32::try_from(h).ok()?, pixels)
    };
    to_rgba(&mut pixels);
    encode_png(width, height, &pixels)
}

/// BGRA prémultiplié (Windows) vers RGBA. Sans transparence du tout : l'icône est opaque.
fn to_rgba(pixels: &mut [u8]) {
    let has_alpha = pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
    for p in pixels.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
        if !has_alpha {
            p[3] = 255;
        } else if p[3] != 0 && p[3] != 255 {
            let a = u16::from(p[3]);
            for c in &mut p[..3] {
                *c = u8::try_from((u16::from(*c) * 255 / a).min(255)).unwrap_or(255);
            }
        }
    }
}

fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(out)
}

/// Pour les tests : icône d'un exécutable du système.
#[doc(hidden)]
pub fn icon_of(path: &Path) -> Option<Vec<u8>> {
    // SAFETY : COM initialisé pour ce thread le temps de la lecture.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let icon = icon_png(&path.to_string_lossy());
    if com {
        // SAFETY : appairé avec le CoInitializeEx réussi ci-dessus.
        unsafe { CoUninitialize() };
    }
    icon
}

/// Pour les tests : nom et description lus dans un exécutable.
#[doc(hidden)]
pub fn names_of(path: &Path) -> (Option<String>, Option<String>) {
    version_names(&path.to_string_lossy())
}
