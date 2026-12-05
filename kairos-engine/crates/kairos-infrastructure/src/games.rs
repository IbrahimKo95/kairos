//! Reconnaître un jeu à partir de son exécutable, pour tous les jeux sans liste écrite à la
//! main : règles indépendantes de Windows (testées partout). La lecture du premier plan, du nom
//! et de l'icône sur le PC est dans `windows::games`.
//!
//! Un programme au premier plan est pris pour un jeu :
//! - s'il occupe tout l'écran (plein écran ou fenêtre sans bord), ou
//! - s'il est installé dans une bibliothèque de jeux (Steam, Epic, Riot, Xbox, GOG, Ubisoft, EA)
//!   et prend presque tout l'écran,
//!
//! sauf s'il fait partie des programmes qui ne sont jamais des jeux (navigateurs, lecteurs
//! vidéo, lanceurs, Windows lui-même…).

use std::path::Path;

use kairos_domain::GameId;

/// Jeux suivis par une intégration (événements, détection des kills) : leur identifiant ne
/// doit pas dépendre du nom lu sur le PC.
const INTEGRATED: &[(&str, &str, &str)] = &[
    ("valorant-win64-shipping.exe", "valorant", "VALORANT"),
    (
        "league of legends.exe",
        "league_of_legends",
        "League of Legends",
    ),
    ("cs2.exe", "cs2", "Counter-Strike 2"),
];

/// Programmes qui peuvent passer en plein écran sans être des jeux.
const NEVER_GAMES: &[&str] = &[
    // Windows
    "explorer.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "applicationframehost.exe",
    "lockapp.exe",
    "textinputhost.exe",
    "screenclippinghost.exe",
    "snippingtool.exe",
    "taskmgr.exe",
    "systemsettings.exe",
    "dwm.exe",
    // Kairos
    "kairos.exe",
    "kairos-ui.exe",
    "kairosd.exe",
    // Navigateurs
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "opera_gx.exe",
    "vivaldi.exe",
    "arc.exe",
    "msedgewebview2.exe",
    // Vidéo, musique, présentation
    "vlc.exe",
    "mpc-hc64.exe",
    "mpc-hc.exe",
    "mpc-be64.exe",
    "potplayermini64.exe",
    "potplayermini.exe",
    "wmplayer.exe",
    "video.ui.exe",
    "microsoft.media.player.exe",
    "spotify.exe",
    "netflix.exe",
    "powerpnt.exe",
    "photos.exe",
    // Communication, diffusion
    "discord.exe",
    "teams.exe",
    "ms-teams.exe",
    "zoom.exe",
    "obs64.exe",
    "streamlabs obs.exe",
    // Lanceurs et leurs fenêtres
    "steam.exe",
    "steamwebhelper.exe",
    "epicgameslauncher.exe",
    "riot client.exe",
    "riotclientservices.exe",
    "riotclientux.exe",
    "riotclientuxrender.exe",
    // Le salon de League of Legends : seule la partie (`League of Legends.exe`) est un jeu.
    "leagueclient.exe",
    "leagueclientux.exe",
    "leagueclientuxrender.exe",
    "battle.net.exe",
    "eadesktop.exe",
    "galaxyclient.exe",
    "upc.exe",
    "ubisoftconnect.exe",
    "xboxpcapp.exe",
    "gamebar.exe",
    "crashreportclient.exe",
    "unitycrashhandler64.exe",
    // Développement
    "code.exe",
    "devenv.exe",
    "windowsterminal.exe",
];

/// Dossiers de bibliothèques : le dossier qui suit porte le nom du jeu.
const LIBRARIES: &[&str] = &[
    "\\steamapps\\common\\",
    "\\epic games\\",
    "\\riot games\\",
    "\\xboxgames\\",
    "\\gog games\\",
    "\\gog galaxy\\games\\",
    "\\ubisoft game launcher\\games\\",
    "\\ea games\\",
];

/// Noms de produit qui disent le moteur du jeu, pas le jeu.
const GENERIC_NAMES: &[&str] = &[
    "unrealgame",
    "ue4game",
    "ue5game",
    "unity",
    "unityplayer",
    "shipping",
    "game",
    "launcher",
    "bootstrapper",
    "client",
];

/// Suffixes d'exécutables ajoutés par les moteurs, retirés pour faire un nom lisible.
const EXE_SUFFIXES: &[&str] = &[
    "-win64-shipping",
    "-wingdk-shipping",
    "-shipping",
    "-win64",
    "_win64",
    "_x64",
    "_dx12",
    "_dx11",
    "x64",
];

/// Ce que le premier plan montre, lu par l'adaptateur Windows.
#[derive(Debug, Clone, PartialEq)]
pub struct Foreground {
    pub exe_path: String,
    /// La fenêtre couvre tout son écran.
    pub fullscreen: bool,
    /// Part de l'écran couverte par la fenêtre (0 à 1).
    pub coverage: f32,
}

fn exe_name(path: &str) -> String {
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .to_lowercase()
}

/// Le programme au premier plan est-il un jeu ?
#[must_use]
pub fn looks_like_game(fg: &Foreground) -> bool {
    let exe = exe_name(&fg.exe_path);
    if INTEGRATED.iter().any(|(known, ..)| *known == exe) {
        return true;
    }
    if NEVER_GAMES.contains(&exe.as_str()) {
        return false;
    }
    // Dans le dossier d'un jeu intégré, seul son exécutable est le jeu : le reste est son
    // lanceur, son salon ou son patcheur (Riot Client rangé sous `League of Legends\`…).
    if library_folder(&fg.exe_path).is_some_and(|folder| integrated_id(&folder)) {
        return false;
    }
    fg.fullscreen || (library_folder(&fg.exe_path).is_some() && fg.coverage >= 0.6)
}

/// Le dossier de bibliothèque est celui d'un jeu intégré (`League of Legends`, `VALORANT`).
fn integrated_id(folder: &str) -> bool {
    let id = GameId::new(folder);
    INTEGRATED.iter().any(|(_, known, _)| id.as_str() == *known)
}

/// Nom du dossier du jeu dans une bibliothèque (`…\steamapps\common\Elden Ring\…`).
#[must_use]
pub fn library_folder(path: &str) -> Option<String> {
    let lower = path.to_lowercase().replace('/', "\\");
    LIBRARIES.iter().find_map(|marker| {
        let start = lower.find(marker)? + marker.len();
        // Même découpe sur le chemin d'origine pour garder les majuscules.
        let rest = path.get(start..)?;
        let folder = rest.split(['\\', '/']).next()?.trim();
        // L'exécutable lui-même n'est pas un dossier de jeu.
        (!folder.is_empty() && rest.len() > folder.len()).then(|| folder.to_owned())
    })
}

fn meaningful(name: Option<&str>) -> Option<String> {
    let name = name?.trim().trim_end_matches(['®', '™']).trim();
    let lower = name.to_lowercase();
    let generic = lower.is_empty()
        || lower.contains("unreal")
        || GENERIC_NAMES.contains(&lower.as_str())
        || lower.ends_with(".exe");
    (!generic).then(|| name.to_owned())
}

fn from_exe_stem(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let mut stem = Path::new(file)
        .file_stem()
        .map_or_else(|| file.to_owned(), |s| s.to_string_lossy().into_owned());
    for suffix in EXE_SUFFIXES {
        if stem.to_lowercase().ends_with(suffix) && stem.len() > suffix.len() {
            stem.truncate(stem.len() - suffix.len());
        }
    }
    let spaced = stem.replace(['_', '-'], " ");
    let spaced = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    if spaced.is_empty() {
        file.to_owned()
    } else {
        spaced
    }
}

/// Identifiant et nom d'un jeu. Ordre : jeu intégré, dossier de bibliothèque, nom de produit
/// puis description lus dans l'exécutable, enfin le nom du fichier nettoyé.
#[must_use]
pub fn identify(
    exe_path: &str,
    product: Option<&str>,
    description: Option<&str>,
) -> (GameId, String) {
    let exe = exe_name(exe_path);
    if let Some((_, id, name)) = INTEGRATED.iter().find(|(known, ..)| *known == exe) {
        return (GameId::new(id), (*name).to_owned());
    }
    let name = library_folder(exe_path)
        .or_else(|| meaningful(product))
        .or_else(|| meaningful(description))
        .unwrap_or_else(|| from_exe_stem(exe_path));
    (GameId::new(&name), name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fg(path: &str, fullscreen: bool, coverage: f32) -> Foreground {
        Foreground {
            exe_path: path.into(),
            fullscreen,
            coverage,
        }
    }

    #[test]
    fn fullscreen_programs_are_games_unless_they_never_are() {
        assert!(looks_like_game(&fg(r"D:\Jeux\Hades\Hades.exe", true, 1.0)));
        assert!(!looks_like_game(&fg(
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            true,
            1.0
        )));
        assert!(!looks_like_game(&fg(r"C:\Windows\explorer.exe", true, 1.0)));
        // Fenêtré : seulement depuis une bibliothèque de jeux, et assez grand.
        let steam = r"C:\Program Files (x86)\Steam\steamapps\common\Hades\x64\Hades.exe";
        assert!(looks_like_game(&fg(steam, false, 0.8)));
        assert!(!looks_like_game(&fg(steam, false, 0.3)));
        assert!(!looks_like_game(&fg(r"C:\Outils\notes.exe", false, 0.9)));
        // Un lanceur installé dans la bibliothèque n'est pas un jeu.
        let epic = r"C:\Program Files (x86)\Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe";
        assert!(!looks_like_game(&fg(epic, true, 1.0)));
        // Le Riot Client, même rangé dans le dossier de League of Legends, n'est pas la partie.
        let riot =
            r"D:\Riot Games\League of Legends\Riot Client\RiotClientElectron\Riot Client.exe";
        assert!(!looks_like_game(&fg(riot, true, 1.0)));
        assert!(!looks_like_game(&fg(
            r"C:\Riot Games\Riot Client\RiotClientElectron\Riot Client.exe",
            true,
            1.0
        )));
        // Ni le salon, ni un autre programme du dossier d'un jeu intégré.
        assert!(!looks_like_game(&fg(
            r"C:\Riot Games\League of Legends\LeagueClientUx.exe",
            true,
            1.0
        )));
        assert!(!looks_like_game(&fg(
            r"C:\Riot Games\VALORANT\live\VALORANT.exe",
            true,
            1.0
        )));
        // Jeu intégré : reconnu même fenêtré.
        assert!(looks_like_game(&fg(
            r"C:\Riot Games\League of Legends\Game\League of Legends.exe",
            false,
            0.4
        )));
    }

    #[test]
    fn names_come_from_the_library_folder_first() {
        let (id, name) = identify(
            r"C:\Program Files (x86)\Steam\steamapps\common\ELDEN RING\Game\eldenring.exe",
            Some("ELDEN RING™"),
            None,
        );
        assert_eq!((id.as_str(), name.as_str()), ("elden_ring", "ELDEN RING"));
        let (_, name) = identify(
            r"C:\XboxGames\Forza Horizon 5\Content\ForzaHorizon5.exe",
            None,
            None,
        );
        assert_eq!(name, "Forza Horizon 5");
    }

    #[test]
    fn engine_names_are_skipped_for_the_real_one() {
        let path = r"D:\Jeux\Palworld\Pal\Binaries\Win64\Palworld-Win64-Shipping.exe";
        assert_eq!(
            identify(path, Some("UnrealGame"), Some("Palworld")).1,
            "Palworld"
        );
        assert_eq!(identify(path, Some("UnrealGame"), None).1, "Palworld");
        assert_eq!(
            identify(r"D:\x\Hollow_Knight.exe", Some("Hollow Knight"), None).1,
            "Hollow Knight"
        );
        assert_eq!(
            identify(r"D:\x\super_game_x64.exe", None, None).1,
            "super game"
        );
    }

    #[test]
    fn integrated_games_keep_their_ids() {
        let (id, name) = identify(
            r"C:\Riot Games\VALORANT\live\ShooterGame\Binaries\Win64\VALORANT-Win64-Shipping.exe",
            Some("UnrealGame"),
            None,
        );
        assert_eq!((id.as_str(), name.as_str()), ("valorant", "VALORANT"));
        assert_eq!(
            identify(
                r"C:\S\steamapps\common\Counter-Strike Global Offensive\game\bin\win64\cs2.exe",
                None,
                None
            )
            .0
            .as_str(),
            "cs2"
        );
    }
}
