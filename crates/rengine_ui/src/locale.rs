//! Presentation preferences for a synchronous editor pass. Project names, model
//! identifiers, generated text and the tool protocol stay in their original form.

use std::{borrow::Cow, cell::Cell};

mod export;
pub(crate) use export::{counted, failure, issue, step};

#[derive(Clone, Copy)]
struct Display {
    turkish: bool,
    high_contrast: bool,
}

thread_local! {
    static DISPLAY: Cell<Display> = const { Cell::new(Display { turkish: false, high_contrast: false }) };
}

/// Keep nested and sequential editor windows independent, including early exits.
pub(crate) fn with_display<R>(turkish: bool, high_contrast: bool, draw: impl FnOnce() -> R) -> R {
    struct Restore(Display);
    impl Drop for Restore {
        fn drop(&mut self) {
            DISPLAY.set(self.0);
        }
    }
    let _restore = Restore(DISPLAY.replace(Display {
        turkish,
        high_contrast,
    }));
    draw()
}

pub(crate) fn high_contrast() -> bool {
    DISPLAY.get().high_contrast
}

/// For texts that a shared function writes in both languages.
pub(crate) fn turkish() -> bool {
    DISPLAY.get().turkish
}

pub(crate) fn tr<'a>(english: &'a str, turkish: &'a str) -> &'a str {
    if DISPLAY.get().turkish {
        turkish
    } else {
        english
    }
}

/// Text for places outside the panels, such as the window title or a drop target.
pub fn localize(text: &str, turkish: bool) -> Cow<'_, str> {
    with_display(turkish, high_contrast(), || feedback(text))
}

pub(crate) fn blender_shape(shape: &str) -> &str {
    tr(
        shape,
        match shape {
            "selected" => "seçili",
            "torus" => "halka",
            "monkey" => "maymun",
            "cone" => "koni",
            "cylinder" => "silindir",
            "sphere" => "küre",
            "cube" => "küp",
            "crate" => "sandık",
            "barrel" => "varil",
            _ => shape,
        },
    )
}

/// Translate editor-owned labels only. Unknown statuses (including third-party
/// diagnostics) remain verbatim, without changing saved conversations or prompts.
pub(crate) fn status(text: &str) -> &str {
    if !DISPLAY.get().turkish {
        return text;
    }
    match text {
        "Model unavailable. Open Models on this profile and choose another model." => {
            "Model kullanılamıyor. Profilde Modeller düğmesini açın ve başka bir model seçin."
        }
        "Loading models…" => "Modeller yükleniyor…",
        "Choose a model, then test and save." => "Bir model seçin, ardından test edip kaydedin.",
        "Install or update Codex CLI and restart REngine." => {
            "Codex CLI kurun veya güncelleyin ve REngine’i yeniden açın."
        }
        "ChatGPT sign-in failed or expired. Sign in again with Codex." => {
            "ChatGPT oturumu açılamadı veya süresi doldu. Codex ile yeniden giriş yapın."
        }
        "Finish signing in in your browser…" => "Tarayıcıda oturum açmayı tamamlayın…",
        "You" => "Siz",
        "Project default" => "Proje varsayılanı",
        "Conversation override" => "Bu sohbete özel seçim",
        "Nothing sent. Draft restored." => "İleti gönderilmedi. Taslak geri yüklendi.",
        "Context defaults adjusted for the configured window." => {
            "Bağlam ayarları model sınırına uyarlandı."
        }
        "Settings storage unavailable." => "Yerel ayarlara erişilemiyor.",
        "Could not save local settings. Check file permissions." => {
            "Ayarlar kaydedilemedi. Dosya izinlerini kontrol edin."
        }
        "You · Scene" => "Siz · Sahne",
        "Preview" => "Önizleme",
        "Review" => "İnceleme",
        "Request failed" => "İstek başarısız",
        "Stopped" => "Durduruldu",
        "Dismissed" => "İptal edildi",
        "Approved once" => "Bir defalık onay verildi",
        "Applied to scene" => "Sahneye uygulandı",
        "No scene changes applied." => "Sahne değişmedi.",
        "Character checkpoint" => "Karakter kayıt noktası",
        "Context" => "Bağlam",
        "Apply" => "Uygula",
        "One proposed change" => "Bir değişiklik önerisi",
        "Meshy will spend credits" => "Meshy kredi harcayacak",
        "Meshy download" => "Meshy’den indir",
        "Spend credits" => "Kredi harca",
        "Download GLB" => "GLB indir",
        "Local Blender workspace" => "Yerel Blender çalışma alanı",
        "Run Blender" => "Blender’ı çalıştır",
        "Preview copy" => "Kopyayı önizle",
        "The scene changed while the model was being prepared" => {
            "Model hazırlanırken sahne değişti"
        }
        "Preview this local copy against the latest scene? This uses no additional credits or downloads." => {
            "Bu yerel kopyayı güncel sahnede önizlemek ister misiniz? Ek kredi veya indirme hakkı kullanılmaz."
        }
        "Texture the last completed Meshy preview? This starts a separate paid task." => {
            "Son tamamlanan Meshy önizlemesine doku eklensin mi? Bu işlem ayrı ücretlendirilir."
        }
        "1/5 · Generate humanoid" => "1/5 · İnsansı karakter oluştur",
        "2/5 · Texture character" => "2/5 · Karaktere doku ekle",
        "3/5 · Rig biped with Meshy" => "3/5 · Meshy ile iki ayaklı iskelet oluştur",
        "4/5 · Download textured GLB for local auto-rig" => {
            "4/5 · Yerel iskelet için dokulu GLB’yi indir"
        }
        "4/5 · Download rigged GLB" => "4/5 · İskeletli GLB’yi indir",
        "5/5 · Validate skin and retarget locomotion" => {
            "5/5 · İskelet bağlantılarını doğrula ve hareketleri uyarla"
        }
        "5/5 · Preview saved player" => "5/5 · Kayıtlı oyuncuyu önizle",
        "Player ready. Play · WASD / arrows to walk, Shift to run, Space to jump." => {
            "Oyuncu hazır. Oynat’a basın. WASD veya ok tuşlarıyla yürüyün, Shift ile koşun ve Boşluk ile zıplayın."
        }
        "Player applied. Could not update the local checkpoint." => {
            "Oyuncu sahneye eklendi. Yerel kayıt noktası güncellenemedi."
        }
        "Waiting for a response…" => "Yanıt bekleniyor…",
        "Response stopped. Edit or retry your message." => {
            "Yanıt durduruldu. Mesajı düzenleyin veya yeniden deneyin."
        }
        "Stopped tracking. Meshy may still charge credits or count a download. See Meshy setup." => {
            "Takip durduruldu. Meshy kredi veya indirme hakkı kullanabilir. Meshy ayarlarına bakın."
        }
        "Dismissed. No changes applied to the scene." => "İptal edildi. Sahne değiştirilmedi.",
        "Applied one edit. Undo with Ctrl+Z." => "Bir düzenleme uygulandı. Ctrl+Z ile geri alın.",
        "Testing account and saving locally…" => "Hesap test edilip cihaza kaydediliyor…",
        "Checking saved account…" => "Kayıtlı hesap denetleniyor…",
        "Removing local account…" => "Yerel hesap kaldırılıyor…",
        "Checking model access…" => "Modele erişim denetleniyor…",
        "You selected this profile. Access verified." => "Bu profili seçtiniz. Erişim doğrulandı.",
        "Approve REngine in your browser to connect Meshy…" => {
            "Meshy’ye bağlanmak için tarayıcınızda REngine’e izin verin…"
        }
        "Checking Meshy balance…" => "Meshy bakiyesi kontrol ediliyor…",
        "Disconnecting Meshy…" => "Meshy bağlantısı kesiliyor…",
        "Loading Meshy models…" => "Meshy modelleri yükleniyor…",
        "Checking Meshy task…" => "Meshy görevi kontrol ediliyor…",
        "Checking Blender…" => "Blender denetleniyor…",
        "Building a copy in a private Blender workspace…" => {
            "Özel Blender çalışma alanında bir kopya oluşturuluyor…"
        }
        "Submitting approved request to Meshy…" => "Onaylanan istek Meshy’ye gönderiliyor…",
        "Downloading and validating Meshy model…" => "Meshy modeli indirilip doğrulanıyor…",
        "Connected to Meshy. Balance verified." => "Meshy’ye bağlanıldı. Bakiye doğrulandı.",
        "Meshy disconnected." => "Meshy bağlantısı kesildi.",
        "Meshy accepted the request. Tracking progress…" => {
            "Meshy isteği kabul etti. İlerleme izleniyor…"
        }
        "Meshy model ready. Open Skills › Meshy to download or refine." => {
            "Meshy modeli hazır. İndirmek veya iyileştirmek için Beceriler › Meshy’yi açın."
        }
        "Meshy reported a failed or canceled task." => {
            "Meshy görevi başarısız oldu veya iptal edildi."
        }
        "Queued" => "Sırada",
        "Generating" => "Oluşturuluyor",
        "Local Blender installation verified." => "Yerel Blender kurulumu doğrulandı.",
        "The local worker is unavailable." => "Yerel işlem başlatılamıyor.",
        "No staged action is available." => "Bekleyen işlem yok.",
        "Cannot read or save the local character job. Check the character storage directory." => {
            "Yerel karakter görevi okunamadı veya kaydedilemedi. Karakterlerin kayıt klasörünü kontrol edin."
        }
        "Select a supported solid object first." => "Önce desteklenen bir katı nesne seçin.",
        "The scene changed during this request. Review the scene and try again." => {
            "İstek sırasında sahne değişti. Sahneyi inceleyip tekrar deneyin."
        }
        "Meshy prompts must be between 1 and 600 characters." => {
            "Meshy istemi 1 ile 600 karakter arasında olmalıdır."
        }
        "Character step failed. Resume in AI Account › Meshy, or choose Local rig after texturing." => {
            "Karakter işlemi başarısız oldu. YZ hesabı › Meshy’den devam edin veya doku ekledikten sonra Yerel iskelet’i seçin."
        }
        "No clear ground for a player. Clear some space and resume the saved character." => {
            "Oyuncu için boş zemin bulunamadı. Yer açıp kayıtlı karakterden devam edin."
        }
        "That player is already in the scene. Use Redo to restore an undone player." => {
            "Bu oyuncu zaten sahnede. Geri alınan oyuncuyu Yinele ile geri getirin."
        }
        "Check the model, API base URL and key. Remote servers require HTTPS." => {
            "Modeli, API temel adresini ve anahtarını kontrol edin. Uzak sunucular HTTPS gerektirir."
        }
        "Connect this provider under AI Account first." => {
            "Önce YZ hesabı menüsünden bu sağlayıcıya bağlanın."
        }
        "Could not access the operating system credential store." => {
            "İşletim sisteminin kimlik bilgileri deposuna erişilemedi."
        }
        "Access denied. Check your API key and model permissions." => {
            "Erişim reddedildi. API anahtarınızı ve model izinlerini kontrol edin."
        }
        "Model unavailable. Check the model ID and API base URL." => {
            "Model kullanılamıyor. Model kimliğini ve API temel adresini kontrol edin."
        }
        "Provider quota or rate limit reached. Check your account and retry later." => {
            "Sağlayıcının kota veya istek sınırına ulaşıldı. Hesabınızı kontrol edip daha sonra tekrar deneyin."
        }
        "Request failed. Check the connection and provider tool support." => {
            "İstek başarısız oldu. Bağlantınızı ve sağlayıcının araç desteğini kontrol edin."
        }
        "Context full. Shorten the draft, detach the scene or start another chat. Nothing sent." => {
            "Bağlam dolu. Taslağı kısaltın, sahneyi eklerden çıkarın veya yeni sohbet başlatın. Hiçbir şey gönderilmedi."
        }
        "Enter a request of 1 to 4096 characters." => {
            "1 ile 4096 karakter arasında bir istek yazın."
        }
        "Invalid or incomplete tool calls. Try a smaller edit or another tool-capable model." => {
            "Araç çağrıları geçersiz veya eksik. Daha küçük bir değişiklik veya araç destekli başka bir model deneyin."
        }
        "Sign in to Meshy to continue." => "Devam etmek için Meshy’de oturum açın.",
        "Could not open Meshy sign-in on this computer." => {
            "Meshy oturum açma sayfası bu cihazda açılamadı."
        }
        "Meshy sign-in timed out. Please try again." => {
            "Meshy oturum açma süresi doldu. Yeniden deneyin."
        }
        "Meshy did not authorize this connection." => "Meshy bu bağlantıya izin vermedi.",
        "Disconnected locally. Revoke REngine in Meshy Authorized Apps." => {
            "Yerel bağlantı kesildi. Meshy’de Authorized Apps bölümünden REngine’in iznini kaldırın."
        }
        "Meshy is unreachable. Check your connection and try again." => {
            "Meshy’ye ulaşılamıyor. Bağlantınızı kontrol edip yeniden deneyin."
        }
        "Meshy is busy. Wait before retrying." => "Meshy meşgul. Yeniden denemeden önce bekleyin.",
        "Invalid Meshy prompt or model selection." => "Meshy istemi veya model seçimi geçersiz.",
        "Meshy declined the request. Check your plan, credits and download allowance." => {
            "Meshy isteği reddetti. Planınızı, kredilerinizi ve indirme kotanızı kontrol edin."
        }
        "Could not verify the Meshy response." => "Meshy yanıtı doğrulanamadı.",
        "Expected a Meshy GLB file up to 64 MiB." => {
            "En fazla 64 MiB boyutunda bir Meshy GLB dosyası bekleniyor."
        }
        "The four latest entries stay intact. No older turns to compact." => {
            "Son dört kayıt korunur. Sıkıştırılacak eski ileti yok."
        }
        "No smaller safe summary. Keep chatting or start another conversation. History unchanged." => {
            "Kayıpsız daha kısa bir özet üretilemedi. Sohbete devam edin veya yeni bir sohbet başlatın. Geçmiş değişmedi."
        }
        "Summary and transcript disagree. Open a new conversation. Nothing sent." => {
            "Özetle sohbet geçmişi uyuşmuyor. Yeni bir sohbet açın. Hiçbir şey gönderilmedi."
        }
        "Threshold would consume the reply buffer. Check Context for the valid range." => {
            "Eşik, yanıt için ayrılan alanı aşar. Geçerli aralığı Bağlam menüsünde kontrol edin."
        }
        "Use /compact or /autocompact [on|off|1-99%]. Commands run locally." => {
            "/compact veya /autocompact [on|off|1-99%] kullanın. Komutlar cihazda çalışır."
        }
        _ => editor_status(text)
            .or_else(|| room_status(text))
            .unwrap_or(text),
    }
}

/// Feedback from the scene, the asset library and project files.
fn editor_status(text: &str) -> Option<&'static str> {
    Some(match text {
        // History and Play
        "History" => "Geçmiş",
        "Edit undone." => "Düzenleme geri alındı.",
        "Edit restored." => "Düzenleme yinelendi.",
        "Finish or dismiss the current request before Play." => {
            "Oynatmadan önce süren isteği tamamlayın veya iptal edin."
        }
        "Could not capture the mouse. Fly is off." => "Fare yakalanamadı. Uçuş kapatıldı.",
        "Could not open the audio output, or too many clips are playing." => {
            "Ses çıkışı açılamadı veya çok fazla klip çalıyor."
        }
        "All coin positions on this course are taken." => "Parkurda boş altın yuvası kalmadı.",
        // Drop targets
        "Add to the project" => "Projeye ekle",
        "Attach to chat · Nothing is sent" => "Sohbete ekle · Dosya gönderilmez",
        "Place here" => "Buraya yerleştir",
        "Drop a texture or sound onto an object." => {
            "Dokuyu veya sesi bir nesnenin üzerine bırakın."
        }
        "Stop Play before adding files." => "Dosya eklemek için önce oyunu durdurun.",
        "Close the open window before adding files." => {
            "Dosya eklemek için önce açık pencereyi kapatın."
        }
        "Finish or dismiss the current request before adding files." => {
            "Dosya eklemeden önce süren isteği tamamlayın veya iptal edin."
        }
        "Drop files on the scene, Project Files or the chat." => {
            "Dosyayı sahneye, Proje dosyaları’na veya sohbete bırakın."
        }
        "Drop one file here. Project Files accepts several at once." => {
            "Buraya tek dosya bırakın. Proje dosyaları birden çok dosyayı kabul eder."
        }
        "Open a project first, then drop the file into it." => {
            "Önce bir proje açın, ardından dosyayı içine bırakın."
        }
        "Drop the files inside the folder instead of the folder." => {
            "Klasörü değil, içindeki dosyaları bırakın."
        }
        "Drop up to 32 files at a time." => "Tek seferde en fazla 32 dosya bırakın.",
        // Asset library
        "3D · Texture · Sound" => "3B · Doku · Ses",
        "Choose a GLB, glTF with embedded data, PNG, JPEG or PCM WAV file. Export other models from Blender as glTF Binary (.glb)." => {
            "GLB, gömülü glTF, PNG, JPEG veya PCM WAV seçin. Diğer modelleri Blender ile glTF Binary (.glb) olarak dışa aktarın."
        }
        "The file is damaged or refers to other files. Embed textures and buffers, then export it as GLB." => {
            "Dosya bozuk veya bağlantılı kaynak içeriyor. Doku ve verileri gömerek GLB olarak dışa aktarın."
        }
        "Import limit reached (64 MiB per file, 256 MiB in total, 32 assets, 4096 px)." => {
            "Kaynak sınırı aşıldı (64 MiB/dosya, 256 MiB toplam, 32 varlık, 4096 px)."
        }
        "Use a 16-bit PCM WAV file." => "16 bit PCM WAV kullanın.",
        "Use a 16-bit PCM WAV file with 8–192 kHz and up to 16 MiB." => {
            "8–192 kHz, en fazla 16 MiB, 16 bit PCM WAV kullanın."
        }
        "Could not decode the WAV file." => "WAV çözülemedi.",
        "The image is damaged or larger than 4096 pixels." => {
            "Doku bozuk veya 4096 piksel sınırını aşıyor."
        }
        "An asset changed on disk. It was not overwritten." => {
            "Bir kaynak diskte değişmiş. Üzerine yazılmadı."
        }
        "An import is still running." => "Bir aktarım hâlâ sürüyor.",
        "Import canceled." => "Aktarım iptal edildi.",
        "The scene changed during the import. Drop the file again." => {
            "Aktarım sırasında sahne değişti. Dosyayı yeniden bırakın."
        }
        "Import stopped. Try again in edit mode." => {
            "Aktarım durduruldu. Düzenleme modunda yeniden deneyin."
        }
        "Choose a file of the same type." => "Aynı türde bir dosya seçin.",
        "The file name is too long." => "Dosya adı çok uzun.",
        "The object is locked." => "Nesne kilitli.",
        "This model is missing. Import it again." => "Bu model eksik. Yeniden içe aktarın.",
        "Halve the scale" => "Ölçeği yarıya indir",
        "Select an object that uses the attached model." => "Ekli modeli kullanan bir nesne seçin.",
        "Write “place it”, “shrink it” or “apply texture”. The file stays on this computer." => {
            "“Yere koy”, “küçült” veya “doku uygula” yazın. Dosya bu bilgisayarda kalır."
        }
        // Projects
        "Project saved." => "Proje kaydedildi.",
        "Settings saved." => "Ayarlar kaydedildi.",
        "Could not write the file. Check the location, free space and permissions." => {
            "Dosya yazılamadı. Konumu, boş alanı ve yazma iznini kontrol edin."
        }
        "The scene is damaged or not supported by this version. The file was not changed." => {
            "Sahne geçersiz veya bu sürümde desteklenmiyor. Dosya değiştirilmedi."
        }
        "Could not find the folder or scene.json. Choose the new location." => {
            "Klasör veya scene.json bulunamadı. Yeni konumu seçin."
        }
        "Could not read the list of recent projects. Open projects from their folders." => {
            "Son projeler listesi okunamadı. Projeleri klasörlerinden açabilirsiniz."
        }
        "Project opened. Could not save the list of recent projects." => {
            "Proje açıldı, son projeler listesi kaydedilemedi."
        }
        "Could not add Pine Ridge. Existing files were kept." => {
            "Pine Ridge eklenemedi. Mevcut dosyalar korundu."
        }
        "Enter a project name of 1–48 characters without path characters." => {
            "1–48 karakterlik bir proje adı girin. Dosya yolu işaretlerini kullanmayın."
        }
        "Choose a full folder path for the project." => "Proje için tam bir klasör yolu seçin.",
        "A folder with this name already exists. Choose another name." => {
            "Bu adla bir klasör zaten var. Başka bir ad seçin."
        }
        "Choose the full path of the project folder." => "Proje klasörünün tam yolunu seçin.",
        "This folder belongs to another project. Choose the correct location." => {
            "Seçilen klasör başka bir projeye ait. Doğru konumu seçin."
        }
        "The 3D assets of this project exceed the memory limit." => {
            "Bu projenin 3B varlıkları bellek sınırını aşıyor."
        }
        "The scene changed on disk. Your open work is safe and the file was not overwritten." => {
            "Sahne diskte değişti. Açık çalışmanız korunuyor, dosyanın üzerine yazılmadı."
        }
        "One scene can use up to 32 different 3D assets." => {
            "Tek sahnede en fazla 32 farklı 3B varlık saklanabilir."
        }
        "Could not save the start preference." => "Başlangıç tercihi kaydedilemedi.",
        "Stop Play or finish the current request first." => {
            "Önce oyunu durdurun veya bekleyen işlemi tamamlayın."
        }
        "This action is not available right now." => "Bu işlem şu anda kullanılamıyor.",
        // Graphics
        "Could not read the graphics settings. The defaults are in use." => {
            "Grafik ayarları okunamadı. Varsayılanlar kullanılıyor."
        }
        "Could not save the graphics settings. Check the local settings directory." => {
            "Grafik ayarları kaydedilemedi. Yerel ayarlar klasörünü kontrol edin."
        }
        "The graphics driver stopped and was started again. Your work is unchanged." => {
            "Grafik sürücüsü durdu ve yeniden başlatıldı. Çalışmanız olduğu gibi duruyor."
        }
        "The graphics card ran out of memory. The picture quality was lowered." => {
            "Ekran kartının belleği doldu. Görüntü kalitesi düşürüldü."
        }
        "The previous card and interface are in use again." => {
            "Önceki kart ve arabirim yeniden kullanılıyor."
        }
        "The new card or interface failed, so the previous one is in use again." => {
            "Yeni kart veya arabirim çalışmadı, önceki yeniden kullanılıyor."
        }
        "No graphics card works, so the processor draws. Lower the quality if editing is slow." => {
            "Çalışan bir ekran kartı yok, görüntüyü işlemci çiziyor. Düzenleme yavaşsa kaliteyi düşürün."
        }
        "The scene cannot be drawn on this computer. You can still save your project." => {
            "Sahne bu bilgisayarda çizilemiyor. Projenizi yine de kaydedebilirsiniz."
        }
        "Waiting for the graphics driver" => "Grafik sürücüsü bekleniyor",
        "Close again to save and quit" => "Kaydedip çıkmak için yeniden kapatın",
        "The graphics driver did not answer in time." => "Grafik sürücüsü zamanında yanıt vermedi.",
        "the window has no compatible presentation format" => {
            "pencere ile ekran kartının ortak bir görüntü biçimi yok"
        }
        "the graphics card did not finish the first picture in time" => {
            "ekran kartı ilk görüntüyü zamanında tamamlamadı"
        }
        "the graphics card drew a wrong first picture" => {
            "ekran kartının çizdiği ilk görüntü yanlış"
        }
        "the graphics card is out of memory" => "ekran kartının belleği doldu",
        "scene exceeds graphics resource limits" => "Sahne ekran kartının sınırlarını aşıyor.",
        "missing imported mesh or material" => "İçe aktarılan model veya malzeme eksik.",
        "invalid view-projection matrix" => "Kamera görünümü geçersiz.",
        "expected a finite sRGB color in the unit interval" => "Renk değeri geçersiz.",
        // Rejected scene edits
        "Restore the linked asset in Project Files." => {
            "Bağlı kaynağı Proje dosyaları’na geri yükleyin."
        }
        "Unlock the object before editing it." => {
            "Kilitli nesneyi düzenlemek için önce kilidini açın."
        }
        "The parent is missing, would create a loop or is more than 24 levels deep." => {
            "Ebeveyn bulunamadı, döngü oluştu veya 24 seviye aşıldı."
        }
        "This rule needs a collectible and a positive score." => {
            "Bu kural için bir toplanabilir ve pozitif puan seçin."
        }
        "The sun direction, intensity or color is out of range." => {
            "Güneşin yönü, şiddeti veya rengi geçersiz."
        }
        "The object ID is not valid." => "Nesne kimliği geçersiz.",
        "The scene changed in the meantime. Try again." => {
            "Sahne bu sırada değişti. Yeniden deneyin."
        }
        "Change between 1 and 64 objects at a time." => {
            "Tek seferde 1 ile 64 arasında nesne değiştirin."
        }
        "This project cannot store more revisions." => {
            "Bu projede daha fazla sürüm oluşturulamıyor."
        }
        "This object is already in the scene." => "Bu nesne zaten sahnede.",
        "This object is no longer in the scene." => "Bu nesne artık sahnede yok.",
        "Use a unique name of up to 64 characters." => {
            "Kullanılmayan, en fazla 64 karakterlik bir ad girin."
        }
        "Position, rotation or scale is out of range." => {
            "Konum, döndürme veya ölçek geçerli aralığın dışında."
        }
        "The color is not valid." => "Renk geçersiz.",
        "Waiting for an eligible profile. Open Usage & accounts." => {
            "Uygun bir profil bekleniyor. Kullanım ve hesaplar’ı açın."
        }
        "Could not update local account metadata. Check storage or reopen the editor." => {
            "Yerel hesap bilgileri güncellenemedi. Diski kontrol edin veya düzenleyiciyi yeniden açın."
        }
        "Choose a unique profile name." => "Başka profilde olmayan bir ad seçin.",
        "Enter a unique profile name." => "Başka profilde olmayan bir ad girin.",
        "Enter a unique profile name and a valid model ID." => {
            "Başka profilde olmayan bir ad ve geçerli bir model kimliği girin."
        }
        "Profile removed." => "Profil kaldırıldı.",
        "Choose a profile in Usage & accounts first." => {
            "Önce Kullanım ve hesaplar’da bir profil seçin."
        }
        "Wait canceled." => "Bekleme iptal edildi.",
        "Approval expired. Review the waiting message." => {
            "Onayın süresi doldu. Bekleyen mesajı yeniden inceleyin."
        }
        "Rate limit · waiting. Open Usage & accounts." => {
            "Hız sınırı · bekleniyor. Kullanım ve hesaplar’ı açın."
        }
        "Quota reached · waiting. Open Usage & accounts." => {
            "Kota doldu · bekleniyor. Kullanım ve hesaplar’ı açın."
        }
        "Review the waiting message in Usage & accounts first." => {
            "Önce Kullanım ve hesaplar’da bekleyen mesajı inceleyin."
        }
        "Meshy is disabled in Settings." => "Meshy, Ayarlar’da kapalı.",
        "Blender is disabled in Settings." => "Blender, Ayarlar’da kapalı.",
        "This tool is disabled for the current model or settings." => {
            "Bu araç, seçili model veya ayarlar için kapalı."
        }
        "Could not load user or project settings. Using defaults." => {
            "Kullanıcı ve proje ayarları yüklenemedi. Varsayılan ayarlar kullanılacak."
        }
        "Could not load user settings. Using user defaults." => {
            "Kullanıcı ayarları yüklenemedi. Varsayılan kullanıcı ayarları kullanılacak."
        }
        "Could not load project settings. Using project defaults." => {
            "Proje ayarları yüklenemedi. Varsayılan proje ayarları kullanılacak."
        }
        // Phase 6C, game export
        "Folder for the finished game" => "Oyunun kaydedileceği klasör",
        "This scene has no project folder. Create a project in the Project Center first." => {
            "Bu sahnenin proje klasörü yok. Önce Proje Merkezi’nde bir proje oluşturun."
        }
        "Save the project first. The export uses the saved files." => {
            "Önce projeyi kaydedin. Dışa aktarma kayıtlı dosyaları kullanır."
        }
        "The work stopped unexpectedly. Your project did not change. Try again." => {
            "İşlem beklenmedik şekilde durdu. Projeniz değişmedi. Yeniden deneyin."
        }
        "The AI account changed. Read the receiver again before you send. Nothing was sent." => {
            "YZ hesabı değişti. Göndermeden önce alıcıyı yeniden okuyun. Hiçbir şey gönderilmedi."
        }
        "The AI sent an empty answer. Try again or choose another model." => {
            "YZ boş bir yanıt gönderdi. Yeniden deneyin veya başka bir model seçin."
        }
        "Provider credit or spending limit reached. No automatic resubmission." => {
            "Sağlayıcının kredi veya harcama sınırına ulaşıldı. İstek kendiliğinden yeniden gönderilmez."
        }
        "Billing issue. Check account balance and request cost." => {
            "Ödeme sorunu. Hesap bakiyesini ve isteğin ücretini kontrol edin."
        }
        "Temporary provider rate limit. Wait before retrying." => {
            "Sağlayıcı istekleri kısa süreliğine sınırladı. Yeniden denemeden önce biraz bekleyin."
        }
        "It behaves differently from Play in the editor." => {
            "Editördeki Oynat’tan farklı davranıyor."
        }
        "The game files are missing. Extract the whole ZIP file to a folder and start the game from there." => {
            "Oyun dosyaları bulunamadı. ZIP dosyasının tamamını bir klasöre çıkarın ve oyunu oradan başlatın."
        }
        "The game files are damaged. Extract the ZIP file again." => {
            "Oyun dosyaları bozuk. ZIP dosyasını yeniden çıkarın."
        }
        "This game needs a newer version of its program." => {
            "Bu oyun, programının daha yeni bir sürümünü gerektiriyor."
        }
        // Phase 8B
        "Could not find your user folder. Settings and chats are not saved." => {
            "Kullanıcı klasörünüz bulunamadı. Ayarlar ve sohbetler kaydedilmiyor."
        }
        "Settings and chats are not saved. Check free space and permissions." => {
            "Ayarlar ve sohbetler kaydedilmiyor. Boş alanı ve yazma iznini kontrol edin."
        }
        "Wait for the running export, or stop it first." => {
            "Süren dışa aktarmanın bitmesini bekleyin veya önce onu durdurun."
        }
        // Phase 6E: skills
        "Use a SKILL.md file, a skill folder or a ZIP archive." => {
            "SKILL.md dosyası, beceri klasörü veya ZIP arşivi kullanın."
        }
        "Could not read the skill. Check that the file is still there." => {
            "Beceri okunamadı. Dosyanın hâlâ yerinde olduğunu kontrol edin."
        }
        "There is no SKILL.md here." => "Burada SKILL.md yok.",
        "SKILL.md must start with a header: name and description between two --- lines." => {
            "SKILL.md bir başlıkla başlamalı: iki --- satırı arasında name ve description."
        }
        "The skill description must have 1 to 1024 characters." => {
            "Beceri açıklaması 1 ile 1024 karakter arasında olmalı."
        }
        "The skill is too large. Up to 16 MB packed and 64 MB unpacked is allowed." => {
            "Beceri çok büyük. Arşiv en fazla 16 MB, içindekiler en fazla 64 MB olabilir."
        }
        "The skill has too much text. SKILL.md can have 64 KB, all texts together 1 MB." => {
            "Becerideki metin çok uzun. SKILL.md en fazla 64 KB, tüm metinler toplam 1 MB olabilir."
        }
        "The skill has too many files or folders. The limit is 512." => {
            "Beceride çok fazla dosya veya klasör var. En fazla 512 olabilir."
        }
        "The archive has a password. Unpack it and choose the folder." => {
            "Arşiv parolalı. Arşivi açıp klasörünü seçin."
        }
        "The archive is damaged or was packed in an unsupported way." => {
            "Arşiv bozuk veya desteklenmeyen bir yöntemle paketlenmiş."
        }
        "SKILL.md is not UTF-8 text. Save it again as UTF-8." => {
            "SKILL.md UTF-8 metin değil. Dosyayı UTF-8 olarak yeniden kaydedin."
        }
        "This project already has 32 skills. Remove one first." => {
            "Bu projede zaten 32 beceri var. Önce birini kaldırın."
        }
        "Another REngine window is changing these skills. Try again." => {
            "Başka bir REngine penceresi bu becerileri değiştiriyor. Yeniden deneyin."
        }
        "Could not save the skills. Check free space and folder permissions." => {
            "Beceriler kaydedilemedi. Boş alanı ve klasör izinlerini kontrol edin."
        }
        "The skills changed in the meantime. Check the preview again." => {
            "Beceriler bu sırada değişti. Önizlemeyi yeniden kontrol edin."
        }
        "This skill is no longer installed." => "Bu beceri artık kurulu değil.",
        "The skills of this project come from a newer REngine version." => {
            "Bu projenin becerileri daha yeni bir REngine sürümünden geliyor."
        }
        "The skill list was damaged. Skills were recovered and turned off." => {
            "Beceri listesi bozuktu. Beceriler kurtarıldı ve kapatıldı."
        }
        "Skill check canceled." => "Beceri incelemesi iptal edildi.",
        "Open a project first. Every project has its own skills." => {
            "Önce bir proje açın. Her projenin kendi becerileri vardır."
        }
        "Stop Play before changing skills." => "Becerileri değiştirmek için önce oyunu durdurun.",
        "Finish or dismiss the current request before changing skills." => {
            "Becerileri değiştirmeden önce süren isteği tamamlayın veya iptal edin."
        }
        "Skills are still loading." => "Beceriler yükleniyor.",
        "Skills are still loading. Try again in a moment." => {
            "Beceriler yükleniyor. Birazdan yeniden deneyin."
        }
        "The profile folder is not available. Skills cannot be stored." => {
            "Profil klasörüne erişilemiyor. Beceriler kaydedilemez."
        }
        "The reply used a tool that this skill may not use. Nothing changed. See its permissions under Skills." => {
            "Yanıt, bu becerinin kullanamayacağı bir araç istedi. Hiçbir şey değişmedi. İzinleri Beceriler bölümünde görebilirsiniz."
        }
        "Codex tried to use a tool of its own. REngine stopped it. Nothing changed." => {
            "Codex kendi araçlarından birini kullanmaya çalıştı. REngine bunu durdurdu, hiçbir şey değişmedi."
        }
        "Check this skill · Nothing is installed yet" => {
            "Bu beceriyi incele · Henüz hiçbir şey kurulmaz"
        }
        "Drop one skill at a time." => "Becerileri tek tek bırakın.",
        // Phase 6D · external AI programs
        "The scene already looks like this. Nothing would change." => {
            "Sahne zaten böyle görünüyor. Hiçbir şey değişmez."
        }
        "Could not open the connection for AI programs. Switch it off and on again." => {
            "YZ programlarının bağlantısı açılamadı. Kapatıp yeniden açın."
        }
        "Could not save the permissions for AI programs. They apply until you close REngine. Check free space and file permissions." => {
            "YZ programlarının izinleri kaydedilemedi. REngine kapanana kadar geçerlidir. Boş alanı ve dosya izinlerini kontrol edin."
        }
        "The permissions for AI programs could not be read. All of them are off until you allow a program again." => {
            "YZ programlarının izinleri okunamadı. Siz bir programa yeniden izin verene kadar hepsi kapalıdır."
        }
        "The safety copy of the settings could not be saved. Nothing was changed." => {
            "Ayarların güvenlik kopyası kaydedilemedi. Hiçbir şey değiştirilmedi."
        }
        "The server program of REngine is missing. Install REngine again." => {
            "REngine’in sunucu programı eksik. REngine’i yeniden kurun."
        }
        "This preview has just arrived. Look at it, then choose Apply again." => {
            "Bu önizleme az önce geldi. İnceleyip yeniden Uygula’ya basın."
        }
        "Took the preview back. The scene is unchanged." => {
            "Önizlemesini geri çekti. Sahne değişmedi."
        }
        "Take back the last change" => "Son değişikliği geri al",
        "Could not start the work. Try again." => "İşlem başlatılamadı. Yeniden deneyin.",
        _ => return None,
    })
}

/// Shared editing (Phase 7): answers of a room, its connection, its links and its files.
fn room_status(text: &str) -> Option<&'static str> {
    Some(match text {
        // Open, join and leave
        "Enter the name that the others should see." => "Diğerlerinin göreceği bir ad girin.",
        "This is not a valid address. Use a name or an IP address without spaces." => {
            "Bu adres geçerli değil. Boşluk kullanmadan bir alan adı veya IP adresi yazın."
        }
        "Paste an invitation link first." => "Önce bir davet bağlantısı yapıştırın.",
        "Open a project first." => "Önce bir proje açın.",
        "Leave the open room first." => "Önce açık olan odadan ayrılın.",
        "Wait until the room is connected." => "Önce oda bağlantısının kurulmasını bekleyin.",
        "This is your own room. Open it from the list." => "Bu sizin odanız. Listeden açın.",
        "This port is in use. Choose another port." => "Bu port kullanımda. Başka bir port seçin.",
        "The port of this room was in use, so it has a new one. Old links and returning friends need a new invitation." => {
            "Bu odanın portu kullanımdaydı, oda yeni bir port aldı. Eski bağlantılar ve geri dönen arkadaşlarınız için yeni davet gerekir."
        }
        "Could not start the connection to the room." => "Oda bağlantısı başlatılamadı.",
        "Could not create a folder for the shared project." => {
            "Ortak proje için klasör oluşturulamadı."
        }
        "Could not read the saved room. Ask the owner for a new invitation." => {
            "Kayıtlı oda okunamadı. Oda sahibinden yeni bir davet isteyin."
        }
        "This invitation leads to another computer than before. Ask the owner of the room, or forget the room first." => {
            "Bu davet, öncekinden başka bir bilgisayara götürüyor. Oda sahibine sorun ya da önce odayı unutun."
        }
        "This room is not in the list anymore. Ask the owner for a new invitation." => {
            "Bu oda artık listede yok. Oda sahibinden yeni bir davet isteyin."
        }
        "Could not store the room. Check the free space and permissions." => {
            "Oda kaydedilemedi. Boş alanı ve yazma iznini kontrol edin."
        }
        "Could not delete all files of the room." => "Odanın bazı dosyaları silinemedi.",
        "The files of this room are damaged or were made by a newer version." => {
            "Bu odanın dosyaları bozuk veya daha yeni bir sürümle oluşturulmuş."
        }
        "This room is already open in another window." => "Bu oda başka bir pencerede zaten açık.",
        "The files of this project are too large for a room." => {
            "Bu projenin dosyaları bir oda için çok büyük."
        }
        "Could not create the keys of the room." => "Odanın anahtarları oluşturulamadı.",
        "The room is open." => "Oda açıldı.",
        "The room stopped unexpectedly." => "Oda beklenmedik biçimde durdu.",
        "You are in the room." => "Odadasınız.",
        // Invitation links
        "This is not a room invitation. Copy the whole link again." => {
            "Bu bir oda daveti değil. Bağlantının tamamını yeniden kopyalayın."
        }
        "The invitation is incomplete. Copy the whole link again." => {
            "Davet eksik. Bağlantının tamamını yeniden kopyalayın."
        }
        "This invitation needs a newer version of REngine." => {
            "Bu davet için REngine’in daha yeni bir sürümü gerekir."
        }
        "This invitation is too old. Ask for a new link." => {
            "Bu davetin süresi doldu. Yeni bir bağlantı isteyin."
        }
        "This invitation was used already. Ask for a new link." => {
            "Bu davet daha önce kullanıldı. Yeni bir bağlantı isteyin."
        }
        "The owner withdrew this invitation." => "Oda sahibi bu daveti geri çekti.",
        "The room does not accept this invitation. Ask for a new link." => {
            "Oda bu daveti kabul etmiyor. Yeni bir bağlantı isteyin."
        }
        // Connection
        "The connection was closed." => "Bağlantı kapandı.",
        "The room is closed. You return by yourself when its owner opens it again." => {
            "Oda kapalı. Sahibi yeniden açınca kendiliğinden geri bağlanırsınız."
        }
        "The room uses another version of REngine. Everyone needs the same version." => {
            "Oda REngine’in başka bir sürümünü kullanıyor. Herkesin aynı sürümü kullanması gerekir."
        }
        "This editor could not follow the room. Everyone needs the same version of REngine." => {
            "Bu editör odayla eşleşemedi. Herkesin aynı REngine sürümünü kullanması gerekir."
        }
        "The room is busy. Try again in a moment." => "Oda meşgul. Birazdan yeniden deneyin.",
        "The answer did not come from the invited room." => "Yanıt davet edilen odadan gelmedi.",
        "The message is too large." => "İleti çok büyük.",
        "The connection was too slow for this room." => "Bağlantınız bu oda için çok yavaştı.",
        "The room is full." => "Oda dolu.",
        "The owner removed you from this room." => "Oda sahibi sizi bu odadan çıkardı.",
        "The owner closed the room. The project stays open on this computer." => {
            "Oda sahibi odayı kapattı. Proje bu bilgisayarda açık kalır."
        }
        "You entered this room from another window." => "Bu odaya başka bir pencereden girdiniz.",
        "The room did not accept the data of this editor." => {
            "Oda bu editörün gönderdiği veriyi kabul etmedi."
        }
        // Editing together
        "You can only look around in this room. Ask the owner for permission to edit." => {
            "Bu odada yalnızca izleyebilirsiniz. Düzenlemek için oda sahibinden izin isteyin."
        }
        "You can only look around in this room now." => "Bu odada artık yalnızca izleyebilirsiniz.",
        "The owner lets you edit now." => "Oda sahibi düzenlemenize izin verdi.",
        "Someone is moving this object right now." => "Biri şu anda bu nesneyi taşıyor.",
        "Too many edits wait for the connection. Continue when the room is back." => {
            "Bağlantı bekleyen çok fazla düzenleme var. Oda geri gelince devam edin."
        }
        "This edit is too large for the room." => "Bu düzenleme oda için çok büyük.",
        "The room does not accept more objects or files." => {
            "Oda daha fazla nesne veya dosya kabul etmiyor."
        }
        "The room did not accept this edit." => "Oda bu düzenlemeyi kabul etmedi.",
        "The room could not store this edit. The disk of its owner may be full." => {
            "Oda bu düzenlemeyi kaydedemedi. Oda sahibinin diski dolu olabilir."
        }
        "Following stopped. Your AI request belongs to this scene." => {
            "İzleme durdu. YZ isteğiniz bu sahneye ait."
        }
        "Your version is in the project now." => "Sizin sürümünüz projeye işlendi.",
        "This edit no longer fits the project, so nothing changed." => {
            "Bu düzenleme artık projeye uymuyor, hiçbir şey değişmedi."
        }
        "Others changed the same objects, so this proposal no longer fits. Ask again." => {
            "Diğerleri aynı nesneleri değiştirdi, bu öneri artık uymuyor. Yeniden isteyin."
        }
        "Your changes from outside the room are not in it yet. Save again in a moment." => {
            "Oda dışında yaptığınız değişiklikler henüz odaya eklenmedi. Birazdan yeniden kaydedin."
        }
        "Your changes from outside the room are part of it now." => {
            "Oda dışında yaptığınız değişiklikler artık odada."
        }
        "Your changes from outside the room are too large for it. They stay in the project on this computer." => {
            "Oda dışında yaptığınız değişiklikler oda için çok büyük. Bu bilgisayardaki projede kalırlar."
        }
        // Shared files
        "The room has no space for a model. The others see a box instead." => {
            "Odada bir model için yer yok. Diğerleri onun yerine bir kutu görür."
        }
        "Could not read a file of the room." => "Odanın bir dosyası okunamadı.",
        "A file of the room cannot be used here." => "Odanın bir dosyası burada kullanılamıyor.",
        "Could not store a shared file. Check the free space." => {
            "Ortak bir dosya kaydedilemedi. Boş alanı kontrol edin."
        }
        "A shared file arrived damaged." => "Ortak bir dosya bozuk geldi.",
        "A part of a shared file arrived out of order." => {
            "Ortak bir dosyanın parçası sıra dışı geldi."
        }
        "The room no longer has a shared file." => "Ortak bir dosya artık odada yok.",
        "The room shares more files than one visit can store." => {
            "Oda, tek bir ziyarette saklanabilecek olandan daha fazla dosya paylaşıyor."
        }
        _ => return None,
    })
}

pub(crate) fn meshy_balance(text: &str) -> Cow<'_, str> {
    if DISPLAY.get().turkish && text.starts_with("Meshy connected · ") {
        return text
            .replace("Meshy connected", "Meshy bağlı")
            .replace(" credits", " kredi")
            .replace(" downloads left", " indirme hakkı kaldı")
            .into();
    }
    text.into()
}

pub(crate) fn tool_title(text: &str) -> Cow<'_, str> {
    if DISPLAY.get().turkish
        && let Some((kind @ ("Preview" | "Review"), title)) = text.split_once(" · ")
    {
        return format!("{} · {}", status(kind), feedback(title)).into();
    }
    status(text).into()
}

pub(crate) fn feedback(text: &str) -> Cow<'_, str> {
    if !DISPLAY.get().turkish {
        return text.into();
    }
    // Phase 6D: the name of an external program in front of its message.
    if let Some((name, message)) = text.split_once(" · ")
        && rengine_mcp::Agent::ALL
            .iter()
            .any(|agent| agent.label() == name)
    {
        return format!("{name} · {}", feedback(message)).into();
    }
    if let Some((model, reason)) = text.rsplit_once("  ·  ")
        && reason.ends_with("Access verified.")
    {
        return format!("{model}  ·  {}", connection_reason(reason)).into();
    }
    if text.ends_with("Access verified.") {
        return connection_reason(text);
    }
    if let Some(provider) = text
        .strip_prefix("Removed the saved ")
        .and_then(|s| s.strip_suffix(" account."))
    {
        return format!("Kayıtlı {provider} hesabı kaldırıldı.").into();
    }
    if let Some(n) = text.strip_suffix(" completed Meshy models available.") {
        return format!("{n} tamamlanmış Meshy modeli var.").into();
    }
    if let Some(n) = text.strip_suffix(" proposed changes") {
        return format!("{n} değişiklik önerisi").into();
    }
    if let Some(n) = text
        .strip_prefix("Applied ")
        .and_then(|s| s.strip_suffix(" edits together. Undo with Ctrl+Z."))
    {
        return format!("{n} düzenleme birlikte uygulandı. Ctrl+Z ile geri alın.").into();
    }
    if let Some((start, tokens)) = text
        .strip_suffix(" tokens available for input. Full history retained.")
        .and_then(|s| s.split_once(" earlier entries summarized locally · ~"))
        && let Some((how, entries)) = start.split_once(" · ")
    {
        let how = match how {
            "Compact" => "Sıkıştırma",
            _ => "Otomatik sıkıştırma",
        };
        return format!("{how} · {entries} eski kayıt yerelde özetlendi · girdi için yaklaşık {tokens} token var. Geçmişin tamamı duruyor.").into();
    }
    if let Some(progress) = text.strip_prefix("Generating · ") {
        return format!("Oluşturuluyor · {progress}").into();
    }
    if let Some((names, reason)) = text
        .strip_prefix("Could not import ")
        .and_then(|s| s.rsplit_once(" · "))
    {
        return format!("{names} içe aktarılamadı · {}", status(reason)).into();
    }
    // Phase 8B
    for (before, turkish) in [
        ("Could not open ", "açılamadı"),
        ("Could not write to ", "klasörüne yazılamadı"),
    ] {
        if let Some((path, reason)) = text.strip_prefix(before).and_then(|s| s.rsplit_once(" · "))
        {
            return format!("{path} {turkish} · {}", status(reason)).into();
        }
    }
    // Whole sentences first, so that "a model" is not taken for a name.
    if let Some(known) = room_status(text) {
        return known.into();
    }
    for (before, after, turkish) in NAMED {
        if let Some(name) = text
            .strip_prefix(before)
            .and_then(|s| s.strip_suffix(after))
            .filter(|s| !s.is_empty())
        {
            return turkish.replacen("{}", name, 1).into();
        }
    }
    for (between, after, both, nameless) in PAIRED {
        if let Some((who, item)) = text
            .strip_suffix(after)
            .and_then(|s| s.split_once(between))
            .filter(|(who, _)| !who.is_empty())
        {
            let who = if who == "Someone" { "Biri" } else { who };
            let known = !item.is_empty() && item != "this object";
            let mut parts = if known { both } else { nameless }.split("{}");
            let mut line = parts.next().unwrap_or_default().to_owned();
            for (name, part) in [who, item].into_iter().zip(parts) {
                line.push_str(name);
                line.push_str(part);
            }
            return line.into();
        }
    }
    status(text).into()
}

/// Messages of a room about a person and something they work on: text between both names and
/// after them, translation, and translation for something without a name.
const PAIRED: &[(&str, &str, &str, &str)] = &[
    (
        " is moving ",
        " right now.",
        "{} şu anda {} nesnesini taşıyor.",
        "{} şu anda bu nesneyi taşıyor.",
    ),
    (
        " changed ",
        " after you, so nothing was undone.",
        "{}, {} öğesini sizden sonra değiştirdi. Geri alınan bir şey yok.",
        "{} bunu sizden sonra değiştirdi. Geri alınan bir şey yok.",
    ),
    (
        " changed ",
        " after you. That part stays.",
        "{}, {} öğesini sizden sonra değiştirdi. O kısım korunuyor.",
        "{} bunu sizden sonra değiştirdi. O kısım korunuyor.",
    ),
];

/// Messages about one file, object or count: text before, text after, translation.
const NAMED: &[(&str, &str, &str)] = &[
    (
        "Added ",
        " files to the project.",
        "{} dosya projeye eklendi.",
    ),
    ("Added ", " to the project.", "{} projeye eklendi."),
    (
        "Deleted ",
        " objects. Undo brings them back.",
        "{} nesne silindi. Geri al ile geri gelir.",
    ),
    (
        "Deleted ",
        ". Undo brings it back.",
        "{} silindi. Geri al ile geri gelir.",
    ),
    ("Removed ", " from the project.", "{} projeden kaldırıldı."),
    (
        "Updated ",
        " everywhere it is used.",
        "{} kullanıldığı her yerde güncellendi.",
    ),
    (
        "Attached ",
        " to the chat. Nothing is sent.",
        "{} sohbete eklendi. Dosya gönderilmez.",
    ),
    ("Placed ", " in the scene.", "{} sahneye yerleştirildi."),
    ("", " is already in the project.", "{} zaten projede."),
    ("Applied ", " to the object.", "{} nesneye uygulandı."),
    ("Add ", " files to the project", "{} dosyayı projeye ekle"),
    ("Apply to ", "", "Uygula · {}"),
    ("Local preview · ", "", "Yerel önizleme · {}"),
    (
        "",
        " edit(s) applied. Undo is available.",
        "{} düzenleme uygulandı. Geri alabilirsiniz.",
    ),
    // Phase 6C, game export
    (
        "“",
        "” is missing or damaged. Extract the ZIP file again.",
        "“{}” eksik veya bozuk. ZIP dosyasını yeniden çıkarın.",
    ),
    (
        "invalid fixed update schedule: ",
        "",
        "Oyun kuralları sıraya konamadı: {}",
    ),
    ("fixed update failed: ", "", "Bir oyun kuralı durdu: {}"),
    // Graphics
    (
        "no graphics card works with ",
        "",
        "{} ile çalışan bir ekran kartı yok",
    ),
    (
        "the selected graphics card is not available with ",
        "",
        "seçilen ekran kartı {} ile kullanılamıyor",
    ),
    (
        "surface creation failed: ",
        "",
        "pencereye çizim yapılamıyor: {}",
    ),
    (
        "GPU initialization failed: ",
        "",
        "ekran kartı başlatılamadı: {}",
    ),
    (
        "the graphics card stopped responding: ",
        "",
        "ekran kartı yanıt vermeyi bıraktı: {}",
    ),
    ("GPU failure: ", "", "ekran kartı hatası: {}"),
    // Phase 6E: skills
    ("Skill added: ", "", "Beceri eklendi: {}"),
    ("Skill updated: ", "", "Beceri güncellendi: {}"),
    ("Skill removed: ", "", "Beceri kaldırıldı: {}"),
    ("Skill turned on: ", "", "Beceri açıldı: {}"),
    ("Skill turned off: ", "", "Beceri kapatıldı: {}"),
    (
        "Went back to the earlier version: ",
        "",
        "Önceki sürüme dönüldü: {}",
    ),
    (
        "Skill version changed: ",
        "",
        "Becerinin sürümü değişti: {}",
    ),
    (
        "Several skills found: ",
        ". Choose the folder of one skill.",
        "Birden çok beceri bulundu: {}. Tek bir becerinin klasörünü seçin.",
    ),
    (
        "The SKILL.md header has a mistake near line ",
        ".",
        "SKILL.md başlığında {}. satırın yakınında bir hata var.",
    ),
    (
        "Skill name not allowed: ",
        ". Use a-z, 0-9 and single hyphens.",
        "Beceri adı uygun değil: {}. a-z, 0-9 ve tek kısa çizgi kullanın.",
    ),
    (
        "The skill name ",
        " belongs to REngine. The skill needs another name.",
        "{} adı REngine’e ait. Beceriye başka bir ad verin.",
    ),
    (
        "File name not allowed in a skill: ",
        "",
        "Beceride uygun olmayan bir dosya adı var: {}",
    ),
    (
        "Two files in the skill share one name: ",
        "",
        "Becerideki iki dosyanın adı aynı: {}",
    ),
    (
        "The skill contains a link to another place: ",
        "",
        "Beceride başka bir yere giden bağlantı var: {}",
    ),
    (
        "Hidden text found in ",
        ". The skill was not opened.",
        "{} içinde gizli metin bulundu. Beceri açılmadı.",
    ),
    (
        "The stored files of this skill are damaged: ",
        "",
        "Bu becerinin kayıtlı dosyaları bozuk: {}",
    ),
    (
        "There is no skill called /",
        " here. Open Skills to see the installed ones.",
        "/{} adında bir beceri yok. Kurulu olanları Beceriler bölümünde görebilirsiniz.",
    ),
    (
        "The skill /",
        " is turned off. Turn it on under Skills.",
        "/{} becerisi kapalı. Beceriler bölümünden açabilirsiniz.",
    ),
    (
        "The skill /",
        " is too long for this model. Choose a model with a larger context. Nothing sent.",
        "/{} becerisi bu model için çok uzun. Bağlamı daha geniş bir model seçin. Hiçbir şey gönderilmedi.",
    ),
    (
        "The skill /",
        " changed after this message was held. Send the message again.",
        "/{} becerisi, mesaj bekletildikten sonra değişti. Mesajı yeniden gönderin.",
    ),
    (
        "The skill /",
        " is no longer available. The chat continues without it.",
        "/{} becerisi artık kullanılamıyor. Sohbet beceri olmadan sürüyor.",
    ),
    (
        "The skill /",
        " is in use from the next message on.",
        "/{} becerisi sonraki mesajdan itibaren kullanılır.",
    ),
    // Phase 6D · setup of an external AI program, always with the name of the file in front
    (
        "",
        " is damaged. REngine did not change it. Repair or delete the file and try again.",
        "{} bozuk. REngine dosyaya dokunmadı. Dosyayı onarın veya silin, sonra yeniden deneyin.",
    ),
    (
        "",
        " already has another entry with the name rengine. Rename it and try again.",
        "{} içinde rengine adlı başka bir kayıt var. O kaydın adını değiştirip yeniden deneyin.",
    ),
    (
        "",
        " is a link to another place. REngine only writes inside the project folder.",
        "{} başka bir yere giden bir bağlantı. REngine yalnızca proje klasörünün içine yazar.",
    ),
    (
        "",
        " was changed by another program just now. Try again.",
        "{} az önce başka bir program tarafından değiştirildi. Yeniden deneyin.",
    ),
    (
        "",
        " could not be read or written. Check the access rights and the free space.",
        "{} okunamadı veya yazılamadı. Erişim izinlerini ve boş alanı kontrol edin.",
    ),
    // Shared editing (Phase 7)
    ("", " joined the room.", "{} odaya katıldı."),
    ("", " left the room.", "{} odadan ayrıldı."),
    (
        "The room has no space for ",
        ". The others see a box instead.",
        "Odada {} için yer yok. Diğerleri onun yerine bir kutu görür.",
    ),
    (
        "Your own changes stay in the project ",
        ". The room opened as a new copy.",
        "Kendi değişiklikleriniz {} projesinde kaldı. Oda yeni bir kopya olarak açıldı.",
    ),
];

fn connection_reason(text: &str) -> Cow<'_, str> {
    if let Some(previous) = text
        .strip_prefix("You switched from ")
        .and_then(|s| s.strip_suffix(". Access verified."))
    {
        return format!("Önceki model {previous}. Erişim doğrulandı.").into();
    }
    status(text).into()
}

/// Translate the editor's approval copy around a prompt, never the prompt itself.
pub(crate) fn review_detail(text: &str) -> Cow<'_, str> {
    if !DISPLAY.get().turkish {
        return text.into();
    }
    if let Some(prompt) =
        text.strip_prefix("Send this prompt to Meshy to create untextured geometry?\n\n")
    {
        return format!(
            "Dokusuz model oluşturmak için bu istem Meshy’ye gönderilsin mi?\n\n{prompt}"
        )
        .into();
    }
    if let Some(name) = text.strip_suffix("\nDownloading this GLB can use your plan allowance. The scene will remain unchanged until you accept the preview.") {
        return format!("{name}\nBu GLB dosyası indirme kotanızdan düşebilir. Önizlemeyi onaylayana kadar sahne değişmeyecek.").into();
    }
    if let Some((notice, prompt)) = text
        .strip_suffix("\n\nResume under AI Account › Meshy.")
        .and_then(|body| body.split_once("\n\n"))
    {
        let notice = match notice {
            "Downloading one GLB may use your plan allowance. The editor will save the file locally, bind Idle, Walk, Run and Jump, then show a preview." => {
                "Bir GLB dosyası indirmek kotanızdan düşebilir. Editör dosyayı cihaza kaydedip durma, yürüme, koşma ve zıplama hareketlerini bağlayacak, ardından önizlemeyi gösterecek."
            }
            "This step spends Meshy credits. The description and job IDs will be saved locally for resume. Each later charge requires separate approval." => {
                "Bu adım Meshy kredisi harcar. Daha sonra devam edebilmeniz için açıklama ve görev kimlikleri cihaza kaydedilir. Sonraki her harcama için ayrı onay gerekir."
            }
            _ => return text.into(),
        };
        return format!(
            "{notice}\n\n{prompt}\n\nYZ hesabı › Meshy bölümünden devam edebilirsiniz."
        )
        .into();
    }
    let known = status(text);
    if known != text {
        return known.into();
    }
    text.split('\n')
        .map(change_line)
        .collect::<Vec<_>>()
        .join("\n")
        .into()
}

/// One line of a scene preview. Object names and numbers stay as they are.
fn change_line(line: &str) -> Cow<'_, str> {
    match line {
        "Sun" => return "Güneş".into(),
        "  Transform unchanged" => return "  Dönüşüm değişmedi".into(),
        _ => {}
    }
    if let Some(name) = line.strip_suffix("  ·  Apply texture") {
        return format!("{name}  ·  Doku uygula").into();
    }
    if line.contains("Bearing ") && line.contains(" lux ") {
        return line
            .replacen("Bearing", "Yön", 1)
            .replacen("Elevation", "Yükseklik", 1)
            .into();
    }
    for (english, turkish) in [
        ("Add ", "Ekle: "),
        ("Delete ", "Sil: "),
        ("  Position (m)", "  Konum (m)"),
        ("  Rotation (XYZW)", "  Döndürme (XYZW)"),
        ("  Scale", "  Ölçek"),
    ] {
        if let Some(rest) = line.strip_prefix(english) {
            return format!("{turkish}{rest}").into();
        }
    }
    line.into()
}

/// Phase 6D: what an external AI program wants to change, one line for every change.
pub(crate) fn proposal_detail(text: &str) -> Cow<'_, str> {
    if !DISPLAY.get().turkish {
        return text.into();
    }
    text.split('\n')
        .map(proposal_line)
        .collect::<Vec<_>>()
        .join("\n")
        .into()
}

fn proposal_line(line: &str) -> Cow<'_, str> {
    proposed_change(line).map_or(line.into(), Cow::from)
}

/// The words of `rengine_mcp::tools::change`. A line that does not fit completely stays as it
/// is, so that the name of an object can never hide a change.
fn proposed_change(line: &str) -> Option<String> {
    if let Some(rest) = line.strip_prefix("Take back: ") {
        return Some(format!("Geri al: {}", proposal_line(rest)));
    }
    if let Some(name) = line.strip_prefix("Remove ") {
        let below = name
            .strip_suffix(" below it")
            .and_then(|s| s.rsplit_once(" and "))
            .filter(|(_, n)| numbers(n));
        return Some(match below {
            Some((name, n)) => format!("Sil: {name} ve altındaki {n} nesne"),
            None => format!("Sil: {name}"),
        });
    }
    if let Some(name) = line
        .strip_prefix("Add file ")
        .and_then(|s| s.strip_suffix(" to the project"))
    {
        return Some(format!("Projeye dosya ekle: {name}"));
    }
    if let Some((name, place)) = line
        .strip_prefix("Add ")
        .and_then(|s| s.strip_suffix(" m"))
        .and_then(|s| s.rsplit_once(" at "))
        .filter(|(_, place)| numbers(place))
    {
        return Some(format!("Ekle: {name}, konum {place} m"));
    }
    if let Some((around, high, lux)) = line
        .strip_prefix("Sun: ")
        .and_then(|s| s.strip_suffix(" lux"))
        .and_then(|s| s.split_once("° around, "))
        .and_then(|(around, s)| {
            s.split_once("° high, ")
                .map(|(high, lux)| (around, high, lux))
        })
        .filter(|(around, high, lux)| [around, high, lux].into_iter().all(|n| numbers(n)))
    {
        return Some(format!(
            "Güneş: yön {around}°, yükseklik {high}°, {lux} lux"
        ));
    }
    line.match_indices(": ").find_map(|(at, colon)| {
        let (name, values) = line.split_at(at);
        let values = changed_values(values.strip_prefix(colon)?)?;
        Some(format!("{name}: {values}"))
    })
}

fn numbers(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || "-., ".contains(c))
}

/// The new values of one object, or nothing if one of them is unknown.
fn changed_values(text: &str) -> Option<String> {
    let more = |turkish: String, rest: &str| match rest.strip_prefix(", ") {
        Some(rest) => Some(format!("{turkish}, {}", changed_values(rest)?)),
        None => rest.is_empty().then_some(turkish),
    };
    // The new name can hold quotes itself, so each of them can be the end.
    if let Some(name) = text.strip_prefix("name “") {
        return name.match_indices('”').find_map(|(at, quote)| {
            let (name, rest) = name.split_at(at);
            more(format!("yeni ad “{name}”"), rest.strip_prefix(quote)?)
        });
    }
    if let Some(color) = text.strip_prefix("color #") {
        let (color, rest) = color.split_at_checked(6)?;
        let valid = color.chars().all(|c| c.is_ascii_hexdigit());
        return valid.then(|| more(format!("renk #{color}"), rest))?;
    }
    for (before, after, turkish) in [
        ("position ", " m", "konum {} m"),
        ("rotation ", "°", "döndürme {}°"),
        ("size ", " m", "boyut {} m"),
        ("role collectible, ", " points", "rol toplanabilir, {} puan"),
        ("moves ", " below it", "altındaki {} nesne de taşınır"),
    ] {
        if let Some((value, rest)) = text.strip_prefix(before).and_then(|s| s.split_once(after)) {
            return numbers(value).then(|| more(turkish.replacen("{}", value, 1), rest))?;
        }
    }
    [
        ("role player", "rol oyuncu"),
        ("role finish", "rol bitiş"),
        ("no role", "rol yok"),
        ("parent", "üst nesne"),
        ("visibility", "görünürlük"),
        ("collision", "çarpışma"),
        ("texture", "doku"),
        ("sound", "ses"),
        ("unchanged", "değişmedi"),
    ]
    .into_iter()
    .find_map(|(english, turkish)| more(turkish.to_owned(), text.strip_prefix(english)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_scope_preserves_language_and_contrast_across_windows() {
        with_display(true, false, || {
            assert_eq!(tr("Play", "Oynat"), "Oynat");
            with_display(false, true, || {
                assert_eq!(tr("Play", "Oynat"), "Play");
                assert!(high_contrast());
            });
            assert!(!high_contrast());
            assert_eq!(tr("Play", "Oynat"), "Oynat");
        });
        assert_eq!(tr("Play", "Oynat"), "Play");
    }

    #[test]
    fn translated_confirmation_preserves_the_exact_meshy_prompt() {
        let prompt = "Apply · Review · decoration";
        let detail =
            format!("Send this prompt to Meshy to create untextured geometry?\n\n{prompt}");
        with_display(true, false, || {
            assert_eq!(status("Spend credits"), "Kredi harca");
            assert_eq!(
                review_detail(&detail).split_once("\n\n").map(|(_, p)| p),
                Some(prompt)
            );
            assert_eq!(status("unrecognized"), "unrecognized");
        });
        assert_eq!(review_detail(&detail), detail);
    }

    #[test]
    fn local_feedback_keeps_names_and_reads_in_both_languages() {
        let failed = "Could not import Kristal · 2.glb · The file name is too long.";
        assert_eq!(localize(failed, false), failed);
        for (english, turkish) in [
            (
                failed,
                "Kristal · 2.glb içe aktarılamadı · Dosya adı çok uzun.",
            ),
            (
                r"Could not open D:\Taş · 2 · Choose the full path of the project folder.",
                r"D:\Taş · 2 açılamadı · Proje klasörünün tam yolunu seçin.",
            ),
            (
                r"Could not write to C:\REngine · Settings and chats are not saved. Check free space and permissions.",
                r"C:\REngine klasörüne yazılamadı · Ayarlar ve sohbetler kaydedilmiyor. Boş alanı ve yazma iznini kontrol edin.",
            ),
            ("Added 3 files to the project.", "3 dosya projeye eklendi."),
            (
                "Added Taş {}.glb to the project.",
                "Taş {}.glb projeye eklendi.",
            ),
            ("Project saved.", "Proje kaydedildi."),
            ("Kristal", "Kristal"),
        ] {
            assert_eq!(localize(english, true), turkish);
        }
        let change = "Add Kristal  ·  X 0.00 m\nLamp\n  Scale  [1.0] › [2.0]\nDelete Door";
        with_display(true, false, || {
            assert_eq!(
                review_detail(change),
                "Ekle: Kristal  ·  X 0.00 m\nLamp\n  Ölçek  [1.0] › [2.0]\nSil: Door"
            );
        });
        assert_eq!(review_detail(change), change);
    }

    #[test]
    fn messages_of_a_room_keep_the_names_of_people_and_objects() {
        for (english, turkish) in [
            ("Deniz joined the room.", "Deniz odaya katıldı."),
            ("Deniz {} left the room.", "Deniz {} odadan ayrıldı."),
            (
                "Deniz is moving Kulübe right now.",
                "Deniz şu anda Kulübe nesnesini taşıyor.",
            ),
            (
                "Deniz is moving this object right now.",
                "Deniz şu anda bu nesneyi taşıyor.",
            ),
            (
                "Someone is moving this object right now.",
                "Biri şu anda bu nesneyi taşıyor.",
            ),
            (
                "Deniz changed Kulübe {} after you, so nothing was undone.",
                "Deniz, Kulübe {} öğesini sizden sonra değiştirdi. Geri alınan bir şey yok.",
            ),
            (
                "Someone changed  after you. That part stays.",
                "Biri bunu sizden sonra değiştirdi. O kısım korunuyor.",
            ),
            (
                "The room has no space for Kristal. The others see a box instead.",
                "Odada Kristal için yer yok. Diğerleri onun yerine bir kutu görür.",
            ),
            (
                "The room has no space for a model. The others see a box instead.",
                "Odada bir model için yer yok. Diğerleri onun yerine bir kutu görür.",
            ),
            (
                "Your own changes stay in the project Köy. The room opened as a new copy.",
                "Kendi değişiklikleriniz Köy projesinde kaldı. Oda yeni bir kopya olarak açıldı.",
            ),
        ] {
            assert_eq!(localize(english, true), turkish);
            assert_eq!(localize(english, false), english);
        }
    }

    /// The runtime, the connection and the server write English. Nothing of it may reach a
    /// Turkish screen without a translation.
    #[test]
    fn every_message_of_a_room_has_a_turkish_text() -> std::io::Result<()> {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let runtime = crates.join("rengine_runtime/src");
        let mut files = vec![runtime.join("room.rs"), runtime.join("studio/shared.rs")];
        let mut folders = vec![
            runtime.join("room"),
            crates.join("rengine_collab/src"),
            crates.join("rengine_server/src"),
        ];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder)? {
                let path = entry?.path();
                if path.ends_with("tests") {
                    continue;
                }
                let list = if path.is_dir() {
                    &mut folders
                } else {
                    &mut files
                };
                list.push(path);
            }
        }
        let mut count = 0;
        for file in files {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            // The server program has a text interface of its own.
            if !name.ends_with(".rs") || ["tests.rs", "main.rs"].contains(&&*name) {
                continue;
            }
            let text = std::fs::read_to_string(&file)?;
            // Only the tests at the end, not a line that names a file with tests.
            let code = text.split("\nmod tests {").next().unwrap_or_default();
            let mut previous = "";
            for line in code.lines().map(str::trim) {
                let above = std::mem::replace(&mut previous, line);
                // Outside the editor only errors carry text for people.
                let error = line.starts_with("#[error(") || above == "#[error(";
                if line.starts_with("//") || !file.starts_with(&runtime) && !error {
                    continue;
                }
                for text in line.split('"').skip(1).step_by(2) {
                    let start = text.starts_with(|c: char| c.is_uppercase() || c == '{');
                    if !start || !text.contains(' ') || !text.ends_with('.') {
                        continue;
                    }
                    // Any name can take the place of a placeholder.
                    let mut message = String::new();
                    for (i, part) in text.split(['{', '}']).enumerate() {
                        message.push_str(if i % 2 == 0 { part } else { "Kristal" });
                    }
                    let turkish = localize(&message, true);
                    assert_ne!(turkish, message, "no translation, {name}");
                    count += 1;
                }
            }
        }
        assert!(count > 40, "only {count} messages found");
        Ok(())
    }

    /// egui draws an empty box for a missing glyph, so check every character that the
    /// editor sources can put on the screen instead of a hand-picked list.
    #[test]
    fn fonts_cover_every_character_in_the_editor_sources() -> std::io::Result<()> {
        fn collect(
            dir: &std::path::Path,
            out: &mut std::collections::BTreeSet<char>,
        ) -> std::io::Result<()> {
            for entry in std::fs::read_dir(dir)? {
                let path = entry?.path();
                if path.is_dir() {
                    collect(&path, out)?;
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(path)?;
                    let code = text.lines().filter(|l| !l.trim_start().starts_with("//"));
                    out.extend(code.flat_map(str::chars).filter(|c| !c.is_ascii()));
                }
            }
            Ok(())
        }
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut used = "çÇğĞıİöÖşŞüÜ".chars().collect();
        for name in ["rengine_ui", "rengine_runtime"] {
            collect(&crates.join(name).join("src"), &mut used)?;
        }
        let ctx = egui::Context::default();
        ctx.begin_pass(egui::RawInput::default());
        let font = egui::FontId::proportional(14.);
        let missing: Vec<_> = used
            .into_iter()
            .filter(|c| !ctx.fonts_mut(|fonts| fonts.has_glyph(&font, *c)))
            .collect();
        let _ = ctx.end_pass();
        assert!(missing.is_empty(), "no glyph for {missing:?}");
        Ok(())
    }
}
