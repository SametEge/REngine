//! Text files for the friend who plays and the author who uploads.

use std::path::Path;

use crate::{Settings, epic};

/// Bytes that the Windows Editor shows correctly in every version.
pub(crate) fn document(text: &str) -> Vec<u8> {
    format!(
        "\u{feff}{}",
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    )
    .into_bytes()
}

fn or_gap(value: &str, turkish: bool) -> &str {
    match value.trim() {
        "" if turkish => "(henüz girilmedi)",
        "" => "(not entered yet)",
        value => value,
    }
}

/// Short note in the ZIP file, in the language of the game.
pub(crate) fn friend(
    title: &str,
    program: &str,
    alternate_keys: bool,
    turkish: bool,
) -> (String, Vec<u8>) {
    let keys = if alternate_keys { "ZQSD" } else { "WASD" };
    let (name, text) = if turkish {
        (
            "Beni oku.txt",
            format!(
                "\
{title}

BAŞLATMA
1. ZIP dosyasının tamamını bir klasöre çıkarın: sağ tıklayın, “Tümünü ayıkla”yı seçin.
2. “{program}” dosyasına çift tıklayın.

Windows ilk açılışta bilgisayarınızı koruduğunu söyleyen bir pencere gösterebilir, çünkü
programın ücretli bir imzası yoktur. Dosyayı tanıdığınız birinden aldıysanız “Ek bilgi”,
ardından “Yine de çalıştır” düğmesine basın.

TUŞLAR
{keys} veya oklar  Hareket
Shift            Koş
Boşluk           Zıpla (oyunda bir karakter varsa)
Sol fare tuşu    Tıklanan yere yürü
Sağ fare tuşu    Kamerayı çevir
Fare tekerleği   Yaklaş ve uzaklaş
Esc              Menü
F11              Tam ekran

GEREKENLER
64 bit Windows 10 veya 11 ve DirectX 12 ya da Vulkan destekleyen bir ekran kartı.
Kurulum, hesap veya internet gerekmez. Silmek için klasörü silmeniz yeterlidir.

Bu oyun REngine ile yapıldı.
"
            ),
        )
    } else {
        (
            "Read me.txt",
            format!(
                "\
{title}

START
1. Extract the whole ZIP file to a folder: right-click it and choose “Extract All”.
2. Double-click “{program}”.

Windows can say “Windows protected your PC” at the first start, because the program has no paid
signature. If you got the file from someone you know, choose “More info” and then “Run anyway”.

KEYS
{keys} or arrows   Move
Shift            Run
Space            Jump (if the game has a character)
Left mouse       Walk to the clicked place
Right mouse      Turn the camera
Mouse wheel      Zoom
Esc              Menu
F11              Full screen

REQUIREMENTS
64-bit Windows 10 or 11 and a graphics card with DirectX 12 or Vulkan.
No installation, account or internet connection. To remove the game, delete its folder.

This game was made with REngine.
"
            ),
        )
    };
    (name.into(), document(&text))
}

/// Upload instructions for Steam.
pub(crate) fn steam(
    title: &str,
    program: &str,
    folder: &Path,
    settings: &Settings,
) -> (String, Vec<u8>) {
    let app = settings.steam_app.trim();
    let depot = settings.steam_depot.trim();
    let folder = folder.display();
    let (name, text) = if settings.instructions_turkish {
        (
            "OKU - Steam.txt",
            format!(
                "\
{title}: Steam'e yükleme

Bu klasör yüklemeye hazır. REngine hiçbir hesaba girmedi, hiçbir şey yüklemedi ve
yayımlamadı. Aşağıdaki adımları siz yaparsınız.

KLASÖRLER
content   Oyuncuların alacağı dosyalar. Elle değiştirmeyin.
scripts   Yükleme programının okuduğu ayarlar. Uygulama {app}, depo {depot}.
output    Yükleme günlükleri buraya yazılır.

BİR KEZ YAPILACAKLAR (https://partner.steamgames.com)
1. Steamworks SDK'yı indirip bir klasöre çıkarın. Yükleme programı içindedir:
   sdk\\tools\\ContentBuilder\\builder\\steamcmd.exe
2. Yüklemeler için ayrı bir Steam hesabı açın. Bu hesaba yalnız “Edit App Metadata” ve
   “Publish App Changes To Steam” yetkilerini verin.
3. {app} uygulamasının Installation bölümünde Windows için bir başlatma seçeneği ekleyin.
   Executable alanına şunu yazın: {program}
4. Depots bölümünde {depot} numaralı deponun bulunduğunu denetleyin.
5. Associated Packages & DLC bölümünde depoyu Developer Comp paketine ve mağaza paketine
   ekleyin.
6. Publish sekmesinden bu ayarları yayımlayın. Yayımlanmamış ayarlarla yükleme başarısız olur.

YÜKLEME
Komut İstemi'ni açın ve steamcmd.exe dosyasının klasörüne geçin. HESAP yerine yükleme
hesabının adını yazın. Parolayı komuta eklemeyin, steamcmd sorduğunda girin.

Önce deneme yapın. Bu komut dosya yüklemez, yalnız günlük ve dosya listesi üretir:
steamcmd.exe +login HESAP +run_app_build \"{folder}\\scripts\\app_build_{app}_preview.vdf\" +quit

Ardından yükleyin:
steamcmd.exe +login HESAP +run_app_build \"{folder}\\scripts\\app_build_{app}.vdf\" +quit

OYUNCULARA AÇMA
Yüklenen sürüm kendiliğinden oyunculara gitmez. Şu sayfada önce bir beta dalına alın:
https://partner.steamgames.com/apps/builds/{app}
Oyunu Steam'den kurup deneyin. Çalışıyorsa aynı sayfadan elle “default” dalına alın.
Yayından önce mağaza sayfası ve oyun sürümü Steam tarafından incelenir.
İçerik anketinde yapay zekâ ile üretilmiş model, görsel, ses ve metinleri belirtin.

Bu klasörü taşırsanız komutlardaki yolları da değiştirin.
Ayrıntılar: https://partner.steamgames.com/doc/sdk/uploading
"
            ),
        )
    } else {
        (
            "README - Steam.txt",
            format!(
                "\
{title}: uploading to Steam

This folder is ready for the upload. REngine has not signed in anywhere and has not uploaded
or published anything. You carry out the steps below yourself.

FOLDERS
content   The files that players receive. Do not change them by hand.
scripts   Settings for the upload program. App {app}, depot {depot}.
output    The upload writes its logs here.

ONCE (https://partner.steamgames.com)
1. Download the Steamworks SDK and extract it to a folder. It contains the upload program:
   sdk\\tools\\ContentBuilder\\builder\\steamcmd.exe
2. Create a separate Steam account for uploads. Give it only the permissions “Edit App
   Metadata” and “Publish App Changes To Steam”.
3. In the Installation section of app {app}, add a launch option for Windows.
   Enter this as the Executable: {program}
4. In the Depots section, check that depot {depot} exists.
5. In the Associated Packages & DLC section, add the depot to the Developer Comp package and
   to the store package.
6. Publish these settings in the Publish tab. An upload fails while they are unpublished.

UPLOAD
Open the Command Prompt and go to the folder of steamcmd.exe. Replace ACCOUNT with the name
of the upload account. Do not add the password to the command. Enter it when steamcmd asks.

Rehearse first. This command uploads nothing and only writes logs and a list of files:
steamcmd.exe +login ACCOUNT +run_app_build \"{folder}\\scripts\\app_build_{app}_preview.vdf\" +quit

Then upload:
steamcmd.exe +login ACCOUNT +run_app_build \"{folder}\\scripts\\app_build_{app}.vdf\" +quit

RELEASE TO PLAYERS
An uploaded build does not reach players by itself. Set it live on a beta branch first:
https://partner.steamgames.com/apps/builds/{app}
Install the game from Steam and try it. If it works, set it live on “default” by hand on the
same page. Steam reviews the store page and the build before a release.
Name models, images, sounds and texts that were made with AI in the Content Survey.

If you move this folder, change the paths in the commands as well.
Details: https://partner.steamgames.com/doc/sdk/uploading
"
            ),
        )
    };
    (name.into(), document(&text))
}

/// Upload instructions for the Epic Games Store.
pub(crate) fn epic(
    title: &str,
    program: &str,
    folder: &Path,
    settings: &Settings,
) -> (String, Vec<u8>) {
    let turkish = settings.instructions_turkish;
    let command = epic::upload(settings, folder, program);
    let secret = epic::SECRET;
    let ids = &settings.epic;
    let [organization, product, artifact, client] =
        [&ids.organization, &ids.product, &ids.artifact, &ids.client]
            .map(|value| or_gap(value, turkish));
    let version = &settings.version;
    let (name, text) = if turkish {
        (
            "OKU - Epic.txt",
            format!(
                "\
{title}: Epic Games Store'a yükleme

Bu klasör yüklemeye hazır. REngine hiçbir hesaba girmedi, hiçbir şey yüklemedi ve
yayımlamadı. Aşağıdaki adımları siz yaparsınız.

KLASÖRLER
build     Oyuncuların alacağı dosyalar (BuildRoot). Elle değiştirmeyin.
cloud     Yükleme programının ara dosyaları (CloudDir). Yükleme bitince silebilirsiniz.

AYARLAR (https://dev.epicgames.com/portal)
Organization ID   {organization}
                  Portalda: Organization > Settings
Product ID        {product}
                  Portalda: Product Settings
Artifact ID       {artifact}
                  Portalda: Artifacts and Binaries > artifact > Edit Details
Client ID         {client}
                  Portalda: Product Settings, BuildPatch Tool bilgileri
BuildVersion      {version}
AppLaunch         {program}
Platform          Windows

YÜKLEME
1. BuildPatch Tool'u Epic'in sayfasından indirip bir klasöre çıkarın.
2. Komut İstemi'ni açın ve BuildPatchTool.exe dosyasının klasörüne geçin.
3. Client Secret değerini yalnız bu pencere için tanımlayın. Hiçbir dosyaya yazmayın ve
   kimseyle paylaşmayın. REngine bu değeri sormaz ve saklamaz:
   set {secret}=portaldaki-client-secret
4. Köşeli parantezli yerleri doldurup aşağıdaki komutu tek satır olarak çalıştırın:

{command}

Aynı BuildVersion bir artifact için yalnız bir kez kullanılabilir. Yeni bir yüklemeden önce
REngine'de sürümü artırıp yeniden dışa aktarın.

WINDOWS'A BAĞLAMA
Yükleme bittiğinde portalda Artifacts and Binaries > artifact sayfasını açın. Yeni sürümün
“…” menüsünden Manage Platforms'u seçip Windows'u işaretleyin. Oyunu Epic Games
Launcher'dan kurup deneyin, ardından yayın için incelemeye gönderin.

Bu klasörü taşırsanız komuttaki yolları da değiştirin.
Ayrıntılar: https://dev.epicgames.com/docs/epic-games-store/publishing-tools/uploading-binaries/bpt-instructions-180
"
            ),
        )
    } else {
        (
            "README - Epic.txt",
            format!(
                "\
{title}: uploading to the Epic Games Store

This folder is ready for the upload. REngine has not signed in anywhere and has not uploaded
or published anything. You carry out the steps below yourself.

FOLDERS
build     The files that players receive (BuildRoot). Do not change them by hand.
cloud     Intermediate files of the upload program (CloudDir). Delete them after the upload.

SETTINGS (https://dev.epicgames.com/portal)
Organization ID   {organization}
                  In the portal: Organization > Settings
Product ID        {product}
                  In the portal: Product Settings
Artifact ID       {artifact}
                  In the portal: Artifacts and Binaries > artifact > Edit Details
Client ID         {client}
                  In the portal: Product Settings, BuildPatch Tool credentials
BuildVersion      {version}
AppLaunch         {program}
Platform          Windows

UPLOAD
1. Download the BuildPatch Tool from Epic's page and extract it to a folder.
2. Open the Command Prompt and go to the folder of BuildPatchTool.exe.
3. Set the client secret for this window only. Do not write it to a file and do not share it.
   REngine never asks for it and never stores it:
   set {secret}=client-secret-from-the-portal
4. Fill in the places in square brackets and run this command as one line:

{command}

One artifact accepts each BuildVersion only once. Before another upload, raise the version in
REngine and export again.

ASSIGN IT TO WINDOWS
After the upload, open Artifacts and Binaries > artifact in the portal. In the “…” menu of the
new version choose Manage Platforms and select Windows. Install the game from the Epic Games
Launcher and try it, then submit it for review.

If you move this folder, change the paths in the command as well.
Details: https://dev.epicgames.com/docs/epic-games-store/publishing-tools/uploading-binaries/bpt-instructions-180
"
            ),
        )
    };
    (name.into(), document(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text((name, bytes): (String, Vec<u8>)) -> Result<String, Box<dyn std::error::Error>> {
        assert!(name.is_ascii() && name.ends_with(".txt"));
        assert!(bytes.starts_with(b"\xef\xbb\xbf"));
        let text = String::from_utf8(bytes)?;
        assert_eq!(text.matches('\n').count(), text.matches("\r\n").count());
        Ok(text)
    }

    #[test]
    fn every_note_exists_in_both_languages_and_names_the_real_files()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut settings = Settings {
            steam_app: "480".into(),
            steam_depot: "481".into(),
            ..Settings::default()
        };
        settings.epic.product = "abc123".into();
        let folder = Path::new(r"D:\Oyunlarım\Kristal-Avi-Steam");
        for turkish in [true, false] {
            let read_me = text(friend("Kristal Avı", "Kristal Avı.exe", turkish, turkish))?;
            assert!(read_me.contains("“Kristal Avı.exe”"));
            assert_eq!(read_me.contains("ZQSD"), turkish);
            assert_eq!(read_me.contains("Yine de çalıştır"), turkish);
            // The explanations of the keys stand in one column.
            let heading = if turkish { "TUŞLAR" } else { "KEYS" };
            let keys = read_me.lines().skip_while(|line| *line != heading);
            let keys: Vec<_> = keys.skip(1).take_while(|line| !line.is_empty()).collect();
            assert_eq!(keys.len(), 8);
            for line in keys {
                let edge: String = line.chars().skip(16).take(2).collect();
                assert!(edge.starts_with(' ') && !edge.ends_with(' '), "{line}");
            }

            settings.instructions_turkish = turkish;
            let steam = text(steam("Kristal Avı", "Kristal-Avi.exe", folder, &settings))?;
            for part in [
                r#""D:\Oyunlarım\Kristal-Avi-Steam\scripts\app_build_480.vdf""#,
                r#""D:\Oyunlarım\Kristal-Avi-Steam\scripts\app_build_480_preview.vdf""#,
                r"sdk\tools\ContentBuilder\builder\steamcmd.exe",
                "https://partner.steamgames.com/apps/builds/480",
                "Kristal-Avi.exe",
            ] {
                assert!(steam.contains(part), "{part}");
            }
            assert_eq!(steam.contains("Parolayı komuta eklemeyin"), turkish);

            let epic = text(epic("Kristal Avı", "Kristal-Avi.exe", folder, &settings))?;
            assert!(epic.contains(&crate::epic::upload(&settings, folder, "Kristal-Avi.exe")));
            assert!(epic.contains("abc123") && epic.contains("[Artifact ID]"));
            assert_eq!(epic.contains("(henüz girilmedi)"), turkish);
        }
        Ok(())
    }
}
