//! Recherche des processus suivis par les pistes audio (jeu, Discord, navigateur…).

use windows::core::Result;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

#[derive(Debug, Clone)]
pub(super) struct Process {
    pub pid: u32,
    pub parent: u32,
    /// Nom de l'exécutable, en minuscules.
    pub exe: String,
}

/// Instantané des processus en cours.
pub(super) fn snapshot() -> Result<Vec<Process>> {
    // SAFETY : instantané ToolHelp lu entrée par entrée puis fermé ; `entry` vit pendant les
    // appels et son `dwSize` est renseigné.
    unsafe {
        let handle = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut entry = PROCESSENTRY32W {
            dwSize: u32::try_from(std::mem::size_of::<PROCESSENTRY32W>()).unwrap_or(0),
            ..Default::default()
        };
        let mut list = Vec::new();
        let mut next = Process32FirstW(handle, &mut entry);
        while next.is_ok() {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            list.push(Process {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                exe: String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase(),
            });
            next = Process32NextW(handle, &mut entry);
        }
        let _ = CloseHandle(handle);
        Ok(list)
    }
}

/// Processus racine du premier exécutable trouvé dans `names` (ordre de priorité). Racine :
/// son parent n'est pas le même programme. La capture inclut ensuite tous ses enfants (Discord
/// et les navigateurs jouent le son depuis un processus enfant).
pub(super) fn find_root(processes: &[Process], names: &[String]) -> Option<u32> {
    names.iter().find_map(|name| {
        let name = name.to_lowercase();
        processes
            .iter()
            .filter(|p| p.exe == name)
            .find(|p| {
                !processes
                    .iter()
                    .any(|parent| parent.pid == p.parent && parent.exe == name)
            })
            .map(|p| p.pid)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, parent: u32, exe: &str) -> Process {
        Process {
            pid,
            parent,
            exe: exe.into(),
        }
    }

    #[test]
    fn picks_the_root_of_a_process_tree_in_priority_order() {
        let list = [
            p(10, 1, "explorer.exe"),
            p(21, 20, "discord.exe"),
            p(20, 10, "discord.exe"),
            p(22, 20, "discord.exe"),
            p(30, 10, "msedge.exe"),
            p(40, 10, "chrome.exe"),
        ];
        let names = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(find_root(&list, &names(&["Discord.exe"])), Some(20));
        assert_eq!(
            find_root(&list, &names(&["chrome.exe", "msedge.exe"])),
            Some(40)
        );
        assert_eq!(find_root(&list, &names(&["cs2.exe"])), None);
    }
}
