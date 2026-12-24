//! Texts of the export screen (Phase 6C). The export core writes its results in English. Their
//! Turkish texts come from the same values, so a new result cannot stay without a translation.

use rengine_core::Kind;
use rengine_export::{ExportError, Issue, Secret, Step, listed, size};

use super::{DISPLAY, feedback, tr};
use crate::export::Failure;

/// A number before a text.
pub(crate) fn counted(count: usize, english: &str, turkish: &str) -> String {
    format!("{count}{}", tr(english, turkish))
}

pub(crate) fn step(step: Step) -> &'static str {
    match step {
        Step::Check => tr("Check the project", "Projeyi denetle"),
        Step::Copy => tr("Write the game files", "Oyun dosyalarını yaz"),
        Step::Test => tr("Test the finished game", "Hazırlanan oyunu dene"),
        Step::Pack => tr("Pack the ZIP file", "ZIP dosyasını oluştur"),
        Step::Verify => tr("Read the result back", "Sonucu yeniden oku ve karşılaştır"),
    }
}

pub(crate) fn issue(issue: &Issue) -> String {
    if !DISPLAY.get().turkish {
        return issue.to_string();
    }
    let list = |names: &[String]| listed(names, |n| format!(" ve {n} tane daha"));
    match issue {
        Issue::ProjectMissing => {
            "Proje klasörü veya scene.json bulunamadı. Projeyi yeni yerinden yeniden açın.".into()
        }
        Issue::ProjectDamaged => {
            "scene.json bozuk veya REngine’in daha yeni bir sürümüyle kaydedilmiş.".into()
        }
        Issue::EmptyStart(scene) => format!(
            "Başlangıç sahnesi “{scene}” boş. Nesne ekleyin veya Sahne panelinden başka bir başlangıç sahnesi seçin."
        ),
        Issue::StartScene(scene, count) => {
            format!("Oyun “{scene}” sahnesinde {count} görünür nesneyle başlıyor.")
        }
        Issue::OtherScenes(names) => format!(
            "Oyuna yalnızca başlangıç sahnesi girer. Dışarıda kalanlar: {}.",
            list(names)
        ),
        Issue::AssetMissing(name, objects) => format!(
            "“{name}” dosyası proje klasöründe yok. Yeniden içe aktarın. Kullanan nesneler: {}.",
            list(objects)
        ),
        Issue::AssetChanged(name, objects) => format!(
            "“{name}” dosyası bozuk veya REngine dışında değiştirilmiş. Yeniden içe aktarın. Kullanan nesneler: {}.",
            list(objects)
        ),
        Issue::Assets(0, _) => {
            "Sahne içe aktarılmış dosya kullanmıyor. Kullanılmayan proje dosyaları oyuna girmez."
                .into()
        }
        Issue::Assets(count, bytes) => format!(
            "Kullanılan dosyalar yerinde ve sağlam: {count} ({}). Kullanılmayan proje dosyaları oyuna girmez.",
            size(*bytes)
        ),
        Issue::BrokenLink(kind, objects) => {
            let (lost, other) = match kind {
                Kind::Model => ("modeli", "model"),
                Kind::Texture => ("dokusu", "doku"),
                Kind::Audio => ("sesi", "ses"),
            };
            format!(
                "Şu nesnelerin {lost} artık projede yok: {}. Başka bir {other} seçin.",
                list(objects)
            )
        }
        Issue::Links => "Her nesnenin modeli, dokusu ve sesi yerinde.".into(),
        Issue::CannotStart(reason) => format!("Oyun başlamıyor: {}", feedback(reason)),
        Issue::NobodyToControl => {
            "Sahnede oyuncu yok. Oyunu açanlar yalnızca çevreye bakabilir. Bir oyuncu veya içe aktarılmış bir karakter ekleyin.".into()
        }
        Issue::SeveralPlayers(name, count) => {
            format!("Sahnede {count} oyuncu var. Yalnızca “{name}” yönetilir.")
        }
        Issue::Goalless => {
            "Toplanacak bir şey ve bitiş yok, bu yüzden oyun kazanılamaz.".into()
        }
        Issue::Unfinished(score, goal, missed) => format!(
            "Otomatik oyun testi {score} / {goal} puana ulaştı ve şunlara yol bulamadı: {}. Bu yolu kendiniz deneyin.",
            list(missed)
        ),
        Issue::TrialStopped => {
            "Sahne otomatik oyun testi için çok büyük. Baştan sona bir kez kendiniz oynayın.".into()
        }
        Issue::Finished(_, 0, seconds) => {
            format!("Otomatik oyun testi {seconds} saniyelik oyunla bitişe ulaştı.")
        }
        Issue::Finished(score, goal, seconds) => format!(
            "Otomatik oyun testi {seconds} saniyelik oyunla {score} / {goal} puan topladı ve kazandı."
        ),
        Issue::CharacterWalks => "Otomatik oyun testi karakteri yürüttü.".into(),
        Issue::CharacterStuck => {
            "Karakter başladığı yerden ayrılamıyor. Onu duvarlardan ve diğer nesnelerden uzaklaştırın.".into()
        }
        Issue::ProgramMissing => {
            "Oyun programı rengine_player editörün yanında yok. REngine’i yeniden kurun.".into()
        }
        Issue::ProgramUnusable => {
            "Oyun programı rengine_player bu sürüme ait değil. REngine’i yeniden kurun.".into()
        }
        Issue::ForeignLibrary(name) => format!(
            "Oyun programı, yeni bir Windows’ta bulunmayan {name} dosyasını gerektiriyor."
        ),
        Issue::DevelopmentProgram => {
            "Oyun programı bir geliştirme sürümü. Oyun, tamamlanmış REngine ile hazırlanana göre daha büyük ve yavaş olur.".into()
        }
        Issue::Program => {
            "Oyun 64 bit Windows 10 ve 11’de kurulum, hesap veya bağlantı olmadan çalışır.".into()
        }
        Issue::Unsigned => {
            "Programın ücretli imzası yok. Windows başka bir bilgisayarda bir kez uyarabilir: Ek bilgi, ardından Yine de çalıştır.".into()
        }
        Issue::Secret(file, kind) => format!(
            "“{file}” içinde {} benzeyen bir bilgi var. Oyunu paylaşmadan önce kaldırın.",
            match kind {
                Secret::Service => "çevrimiçi bir hizmetin anahtarına",
                Secret::Token => "bir erişim jetonuna",
                Secret::Private => "özel bir anahtara",
            }
        ),
        Issue::LocalPath(file) => format!(
            "“{file}” içinde bir bilgisayarın klasör yolu var. Yolda kullanıcı adı bulunabilir."
        ),
        Issue::PhotoPlace(file) => format!(
            "“{file}” fotoğrafında çekildiği yerin bilgisi var. Konum bilgisi olmadan kaydedip yeniden içe aktarın."
        ),
        Issue::NoSecrets => {
            "Oyun dosyalarında anahtar, parola veya hesap bilgisi yok.".into()
        }
        Issue::SteamApp => {
            "Oyununuzun App ID numarasını girin. Numara, Steamworks’teki uygulama sayfasında yazar.".into()
        }
        Issue::SteamDepot => {
            "Depot ID numarasını girin. Numara, Steamworks’te SteamPipe altındaki Depots bölümünde yazar.".into()
        }
        Issue::SteamSameId => {
            "App ID ile Depot ID aynı. İlk depo genellikle bir sonraki numarayı alır. Depots sayfasıyla karşılaştırın.".into()
        }
        Issue::EpicId(name) => format!(
            "{name} yalnızca İngilizce harf, rakam, kısa çizgi ve alt çizgi içerebilir."
        ),
        Issue::EpicLater(names) => {
            format!("Yönergede daha sonra doldurulacak alanlar: {}.", names.join(", "))
        }
        Issue::Version => {
            "Sürüm, boşluksuz 1–100 karakter olmalı: İngilizce harfler, rakamlar ve . + - _".into()
        }
        Issue::Store => "Mağaza ayarları tamam.".into(),
    }
}

pub(crate) fn failure(failure: &Failure) -> String {
    let error = match failure {
        Failure::Editor(text) => return feedback(text).into_owned(),
        Failure::Export(error) => error,
    };
    if !DISPLAY.get().turkish {
        return error.to_string();
    }
    match error {
        ExportError::Cancelled => {
            "Dışa aktarma iptal edildi. Geride dosya bırakılmadı.".into()
        }
        ExportError::Blocked(_) => {
            "Oyun henüz dışa aktarılamıyor. Önce listedeki sorunları giderin.".into()
        }
        ExportError::Folder => "Oyunun kaydedileceği mevcut bir klasör seçin.".into(),
        ExportError::Write(_) => {
            "Seçilen klasöre yazılamadı. Boş alanı ve izinleri kontrol edin veya başka bir klasör seçin.".into()
        }
        ExportError::Silent => {
            "Hazırlanan oyun bu bilgisayarda çalışmadı, bu yüzden dışa aktarılmadı. Bir virüsten koruma programı engellemiş olabilir.".into()
        }
        ExportError::Test(reason) => format!(
            "Hazırlanan oyun kendi testini geçemedi, bu yüzden dışa aktarılmadı: {}",
            feedback(reason)
        ),
        ExportError::Verify => {
            "Yazılan dosyalar doğru okunamadı. Sürücüyü kontrol edip yeniden deneyin.".into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locale::with_display;

    /// Every result, once with the names that it can carry.
    fn all() -> Vec<Issue> {
        let some = || vec!["Taş".to_owned(), "Kapı".to_owned()];
        let mut issues = vec![
            Issue::ProjectMissing,
            Issue::ProjectDamaged,
            Issue::EmptyStart("Orman".into()),
            Issue::StartScene("Orman".into(), 7),
            Issue::OtherScenes(some()),
            Issue::AssetMissing("Şövalye.glb".into(), some()),
            Issue::AssetChanged("Şövalye.glb".into(), some()),
            Issue::Assets(0, 0),
            Issue::Assets(3, 5 << 20),
            Issue::Links,
            Issue::CannotStart("It behaves differently from Play in the editor.".into()),
            Issue::NobodyToControl,
            Issue::SeveralPlayers("Elif".into(), 2),
            Issue::Goalless,
            Issue::Unfinished(2, 4, some()),
            Issue::TrialStopped,
            Issue::Finished(0, 0, 12),
            Issue::Finished(4, 4, 38),
            Issue::CharacterWalks,
            Issue::CharacterStuck,
            Issue::ProgramMissing,
            Issue::ProgramUnusable,
            Issue::ForeignLibrary("vcruntime140.dll".into()),
            Issue::DevelopmentProgram,
            Issue::Program,
            Issue::Unsigned,
            Issue::LocalPath("Taş.glb".into()),
            Issue::PhotoPlace("Duvar.jpg".into()),
            Issue::NoSecrets,
            Issue::SteamApp,
            Issue::SteamDepot,
            Issue::SteamSameId,
            Issue::EpicId("Product ID"),
            Issue::EpicLater(vec!["Product ID", "Client ID"]),
            Issue::Version,
            Issue::Store,
        ];
        let kinds = [Kind::Model, Kind::Texture, Kind::Audio];
        issues.extend(kinds.map(|kind| Issue::BrokenLink(kind, some())));
        let secrets = [Secret::Service, Secret::Token, Secret::Private];
        issues.extend(secrets.map(|kind| Issue::Secret("ayarlar.gltf".into(), kind)));
        issues
    }

    #[test]
    fn every_result_keeps_its_names_and_numbers_in_turkish() {
        for original in all() {
            let english = original.to_string();
            assert_eq!(issue(&original), english);
            let turkish = with_display(true, false, || issue(&original));
            assert_ne!(turkish, english);
            for part in [
                "Orman",
                "Şövalye.glb",
                "Taş",
                "Kapı",
                "Elif",
                "38",
                "12",
                "5.0 MB",
            ] {
                assert_eq!(turkish.contains(part), english.contains(part), "{turkish}");
            }
            for foreign in ["Client ID", "vcruntime140.dll", "ayarlar.gltf", "Duvar.jpg"] {
                assert_eq!(
                    turkish.contains(foreign),
                    english.contains(foreign),
                    "{turkish}"
                );
            }
            assert!(
                turkish.ends_with(['.', '_']) && !turkish.contains("  "),
                "{turkish}"
            );
        }
        let long: Vec<_> = (1..=7).map(|n| format!("Taş {n}")).collect();
        let text = with_display(true, false, || issue(&Issue::OtherScenes(long)));
        assert!(text.ends_with("Taş 4 ve 3 tane daha."), "{text}");
    }

    #[test]
    fn every_failure_says_what_to_do_in_both_languages() {
        let reason = "“Şövalye.glb” is missing or damaged. Extract the ZIP file again.";
        let failures = [
            ExportError::Cancelled,
            ExportError::Blocked(Default::default()),
            ExportError::Folder,
            ExportError::Write(std::io::Error::other("C:\\secret")),
            ExportError::Silent,
            ExportError::Test(reason.into()),
            ExportError::Verify,
        ];
        for error in failures.map(Failure::Export) {
            let english = failure(&error);
            let turkish = with_display(true, false, || failure(&error));
            assert_ne!(turkish, english);
            assert!(!turkish.contains("secret") && !english.contains("secret"));
            assert_eq!(
                turkish.contains("“Şövalye.glb” eksik"),
                english.contains(reason)
            );
        }
        let editor = Failure::Editor("Stop Play or finish the current request first.");
        let turkish = with_display(true, false, || failure(&editor));
        assert!(turkish.starts_with("Önce oyunu durdurun"), "{turkish}");
    }
}
