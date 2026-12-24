//! Words of the game menu. The author chooses the language during the export.

/// Menu language of the running game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Words(pub bool);

impl Words {
    /// The Turkish or the English text.
    pub fn pick(self, english: &'static str, turkish: &'static str) -> &'static str {
        if self.0 { turkish } else { english }
    }
}

/// The language is unknown until the game files are read, so problems appear in both.
pub fn problem(error: &crate::PlayerError) -> String {
    use crate::PlayerError as E;
    use rengine_game::package::PackageError as P;
    let (turkish, english) = match error {
        E::Package(P::Missing) => (
            "Oyun dosyaları bulunamadı. ZIP dosyasının tamamını bir klasöre çıkarın ve oyunu oradan başlatın.".to_owned(),
            P::Missing.to_string(),
        ),
        E::Package(P::Damaged) => (
            "Oyun dosyaları bozuk. ZIP dosyasını yeniden çıkarın.".into(),
            P::Damaged.to_string(),
        ),
        E::Package(P::Newer) => (
            "Bu oyun, programının daha yeni bir sürümünü gerektiriyor.".into(),
            P::Newer.to_string(),
        ),
        E::Package(P::Asset(name)) => (
            format!("“{name}” eksik veya bozuk. ZIP dosyasını yeniden çıkarın."),
            P::Asset(name.clone()).to_string(),
        ),
        other => (
            "Oyun açılamadı veya durdu. Yeniden başlatın. Sorun sürerse ekran kartı sürücüsünü güncelleyin.".into(),
            format!(
                "The game could not start or has stopped. Start it again. If this keeps happening, update the graphics driver.\n\n{other}"
            ),
        ),
    };
    format!("{turkish}\n\n{english}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rengine_game::package::PackageError;

    #[test]
    fn problems_name_the_file_in_both_languages() {
        let missing = problem(&PackageError::Missing.into());
        assert!(missing.contains("ZIP dosyasının tamamını") && missing.contains("whole ZIP file"));
        let asset = problem(&PackageError::Asset("Şövalye.glb".into()).into());
        assert_eq!(asset.matches("“Şövalye.glb”").count(), 2);
    }
}
