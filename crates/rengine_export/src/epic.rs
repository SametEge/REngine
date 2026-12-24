//! Settings for the Epic BuildPatch Tool. Nothing here talks to Epic.
//!
//! Arguments: <https://dev.epicgames.com/docs/epic-games-store/publishing-tools/uploading-binaries/bpt-instructions-180>

use std::path::Path;

use crate::{Epic, Issue, Settings, steam};

/// Environment variable that holds the client secret during an upload.
pub(crate) const SECRET: &str = "EPIC_CLIENT_SECRET";

fn identifiers(epic: &Epic) -> [(&'static str, &str); 4] {
    [
        ("Organization ID", epic.organization.trim()),
        ("Product ID", epic.product.trim()),
        ("Artifact ID", epic.artifact.trim()),
        ("Client ID", epic.client.trim()),
    ]
}

pub(crate) fn check(settings: &Settings, issues: &mut Vec<Issue>) {
    let before = issues.len();
    let all = identifiers(&settings.epic);
    for (name, value) in all {
        let clean = |b: u8| b.is_ascii_alphanumeric() || b"-_".contains(&b);
        if value.len() > 128 || !value.bytes().all(clean) {
            issues.push(Issue::EpicId(name));
        }
    }
    let empty: Vec<_> = all
        .into_iter()
        .filter(|(_, value)| value.is_empty())
        .map(|(name, _)| name)
        .collect();
    if !empty.is_empty() {
        issues.push(Issue::EpicLater(empty));
    }
    if !steam::version(&settings.version) {
        issues.push(Issue::Version);
    }
    if issues.len() == before {
        issues.push(Issue::Store);
    }
}

/// Upload command for the Command Prompt. An empty identifier becomes a visible gap.
pub(crate) fn upload(settings: &Settings, folder: &Path, program: &str) -> String {
    let mut command = "BuildPatchTool.exe".to_owned();
    let names = ["OrganizationId", "ProductId", "ArtifactId", "ClientId"];
    for (name, (label, value)) in names.into_iter().zip(identifiers(&settings.epic)) {
        let value = match value {
            "" => format!("[{label}]"),
            value => value.to_owned(),
        };
        command.push_str(&format!(" -{name}=\"{value}\""));
    }
    // The tool wants forward slashes, and none before the closing quote.
    let folder = folder.to_string_lossy().replace('\\', "/");
    command.push_str(&format!(
        " -ClientSecretEnvVar=\"{SECRET}\" -mode=UploadBinary \
         -BuildRoot=\"{folder}/build\" -CloudDir=\"{folder}/cloud\" \
         -BuildVersion=\"{version}\" -AppLaunch=\"{program}\" -AppArgs=\"\"",
        version = settings.version,
    ));
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(settings: &Settings) -> Vec<Issue> {
        let mut issues = vec![];
        check(settings, &mut issues);
        issues
    }

    #[test]
    fn identifiers_can_wait_but_must_be_clean() {
        let mut settings = Settings::default();
        assert_eq!(
            found(&settings),
            [Issue::EpicLater(vec![
                "Organization ID",
                "Product ID",
                "Artifact ID",
                "Client ID"
            ])]
        );
        settings.epic = Epic {
            organization: "o-abc123".into(),
            product: "0123456789abcdef".into(),
            artifact: " KristalAvi_Win ".into(),
            client: "xyza7891".into(),
        };
        assert_eq!(found(&settings), [Issue::Store]);
        settings.epic.product = "abc\" -mode=Delete".into();
        assert_eq!(found(&settings), [Issue::EpicId("Product ID")]);
        settings.epic.product = "abc".into();
        settings.version = "1.0 beta".into();
        assert_eq!(found(&settings), [Issue::Version]);
    }

    #[test]
    fn the_command_has_every_required_value_and_no_secret() {
        let mut settings = Settings::default();
        settings.epic.artifact = "KristalAvi".into();
        let folder = Path::new(r"D:\Oyunlarım\Kristal-Avi-Epic");
        assert_eq!(
            upload(&settings, folder, "Kristal-Avi.exe"),
            "BuildPatchTool.exe -OrganizationId=\"[Organization ID]\" \
             -ProductId=\"[Product ID]\" -ArtifactId=\"KristalAvi\" -ClientId=\"[Client ID]\" \
             -ClientSecretEnvVar=\"EPIC_CLIENT_SECRET\" -mode=UploadBinary \
             -BuildRoot=\"D:/Oyunlarım/Kristal-Avi-Epic/build\" \
             -CloudDir=\"D:/Oyunlarım/Kristal-Avi-Epic/cloud\" -BuildVersion=\"1.0.0\" \
             -AppLaunch=\"Kristal-Avi.exe\" -AppArgs=\"\""
        );
    }
}
