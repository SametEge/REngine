//! What a person does in each program after the setup. The steps follow the official guides of
//! the programs: code.claude.com/docs/en/mcp, learn.chatgpt.com/docs/extend/mcp,
//! cursor.com/docs/mcp and antigravity.google/docs/mcp. Names of their menus stay in English.
use super::Agent;
use crate::controls::tr;
use std::path::Path;

/// First step: the program has to work in the project folder, because the setup lives there.
pub(super) fn open(agent: Agent) -> &'static str {
    match agent {
        Agent::ClaudeCode => tr(
            "Start Claude Code in the project folder.",
            "Claude Code’u proje klasöründe başlatın.",
        ),
        Agent::Codex => tr(
            "Open the project folder in Codex.",
            "Proje klasörünü Codex’te açın.",
        ),
        Agent::Cursor => tr(
            "Open the project folder in Cursor.",
            "Proje klasörünü Cursor’da açın.",
        ),
        Agent::Antigravity => tr(
            "Open the project folder in Antigravity.",
            "Proje klasörünü Antigravity’de açın.",
        ),
    }
}

/// Second step: every program asks the person before it uses a server of a project.
pub(super) fn trust(agent: Agent) -> &'static str {
    match agent {
        Agent::ClaudeCode => tr(
            "It asks once whether it may use the server “rengine”. Allow it. /mcp shows the connection.",
            "“rengine” sunucusunu kullanmak için bir kez izin ister. İzin verin. Bağlantıyı /mcp ile görebilirsiniz.",
        ),
        Agent::Codex => tr(
            "Confirm that you trust the folder. Until then Codex ignores the settings of a project. /mcp shows the connection.",
            "Klasöre güvendiğinizi onaylayın. Codex o zamana kadar projenin ayarlarını yok sayar. Bağlantıyı /mcp ile görebilirsiniz.",
        ),
        Agent::Cursor => tr(
            "Open “Customize” in the sidebar, find “rengine” and switch it on.",
            "Kenar çubuğunda “Customize” bölümünü açın, “rengine” sunucusunu bulup etkinleştirin.",
        ),
        Agent::Antigravity => tr(
            "Confirm that you trust the folder. Until then Antigravity ignores the connection of a project. “rengine” is listed under “Plugins › Installed › MCP Servers”, in the Antigravity editor under “… › MCP Servers”.",
            "Klasöre güvendiğinizi onaylayın. Antigravity o zamana kadar projenin bağlantısını yok sayar. “rengine”, “Plugins › Installed › MCP Servers” altında, Antigravity editöründe “… › MCP Servers” altında görünür.",
        ),
    }
}

/// A request that shows what is possible and only leads to a preview.
pub(super) fn example() -> &'static str {
    tr(
        "Look at the scene that is open in REngine. Suggest three improvements and prepare the first one as a preview.",
        "REngine’de açık olan sahneye bak. Üç iyileştirme öner ve ilkini önizleme olarak hazırla.",
    )
}

/// The project folder as a person writes it.
pub(super) fn folder(path: &Path) -> String {
    let path = path.to_string_lossy();
    path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned()
}

/// Line for a terminal that starts the program in the project folder. PowerShell, the command
/// prompt and Git Bash read it the same way. `None` for a program without such a command, and
/// for a folder whose name one of these shells would change inside quotes.
pub(super) fn command(agent: Agent, path: &Path) -> Option<String> {
    let folder = folder(path);
    if folder.is_empty()
        || folder.ends_with('\\')
        || folder.contains(['"', '$', '`', '%', '!'])
        || folder.chars().any(char::is_control)
    {
        return None;
    }
    match agent {
        // Claude Code has no option for the folder. `pushd` also changes the drive.
        Agent::ClaudeCode => Some(format!("pushd \"{folder}\"\nclaude")),
        Agent::Codex => Some(format!("codex --cd \"{folder}\"")),
        Agent::Cursor => Some(format!("cursor \"{folder}\"")),
        Agent::Antigravity => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both programs leave out the server of a project until then, without a message about it.
    #[test]
    fn programs_that_wait_for_trust_say_so() {
        for agent in [Agent::Codex, Agent::Antigravity] {
            let step = trust(agent);
            assert!(step.contains("that you trust the folder"), "{step}");
        }
    }

    #[test]
    fn start_commands_keep_the_folder_in_one_piece() {
        let path = Path::new(r"\\?\D:\Oyunlar\Çam Ormanı");
        assert_eq!(folder(path), r"D:\Oyunlar\Çam Ormanı");
        for (agent, line) in [
            (
                Agent::ClaudeCode,
                Some("pushd \"D:\\Oyunlar\\Çam Ormanı\"\nclaude"),
            ),
            (Agent::Codex, Some("codex --cd \"D:\\Oyunlar\\Çam Ormanı\"")),
            (Agent::Cursor, Some("cursor \"D:\\Oyunlar\\Çam Ormanı\"")),
            (Agent::Antigravity, None),
        ] {
            assert_eq!(command(agent, path).as_deref(), line);
        }
        // `D:\` would swallow the closing quote, the others are expanded or run by a shell.
        for odd in [r"D:\", "", r"D:\a$b", r"D:\%TEMP%", "D:\\a`b", "D:\\a\"b"] {
            assert_eq!(command(Agent::Codex, Path::new(odd)), None, "{odd}");
        }
    }
}
