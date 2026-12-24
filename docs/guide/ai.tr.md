# REngine'de yapay zekâ

[English](ai.md)

Bir oyunu yapay zekâ olmadan da baştan sona yapıp paylaşabilirsin. Yapay zekâ, istersen ekleyeceğin bir yardımcıdır. REngine'de kısaca YZ diye yazılır. Sahnene bakar ve değişiklik önerir, neyin uygulanacağına sen karar verirsin. Bu rehber hesap olmadan nelerin çalıştığını, hesabın ne işe yaradığını ve bilgisayarından nelerin çıktığını anlatır.

## Hesap olmadan neler çalışır?

Hiç hesap açmadan şunları yapabilirsin:

- sahne kurmak, oynamak ve kaydetmek,
- model, resim ve ses eklemek,
- [oyununu dışa aktarmak](export.tr.md) ve arkadaşlarınla bir [oda](room.tr.md) açmak,
- [becerileri](skills.tr.md) okumak ve kurmak,
- bilgisayarında Blender varsa onunla 3B model yapmak veya bir modeli sadeleştirmek,
- sohbette bir dosya için basit istekler yazmak.

Sonuncusu şöyle yapılır: Sohbette **+ Dosya** düğmesine bas ve bir model veya resim seç. “Yere koy”, “küçült” veya “doku uygula” yaz, sonra **Önizle** düğmesine bas. REngine bu birkaç isteği kendisi anlar ve hiçbir şey göndermez.

## Hesap ne işe yarar?

Hesabın varsa sohbete kendi cümlelerinle yazabilirsin. Sahnen hakkında soru sorarsın ya da “Evin arkasına üç ağaç koy” gibi bir değişiklik istersin. Mesajını internetteki bir YZ hizmeti okur ve yanıtlar. Bu yüzden o hizmetten bir hesap veya anahtar gerekir. Hizmet bunun için para isteyebilir. REngine'in kendi hesabı yoktur ve sana bir şey satmaz.

Anahtar, hizmetin sitesinden aldığın uzun ve gizli bir yazıdır. Ona API anahtarı da denir. Parola gibi çalışır.

| REngine'deki adı | Sana ne gerekir? | Mesajlarını kim okur? |
|---|---|---|
| ChatGPT (Codex) | Bir ChatGPT hesabı ve bu bilgisayarda Codex programı | OpenAI |
| OpenRouter | Bir OpenRouter hesabı. Tarayıcında giriş yaparsın | OpenRouter ve seçtiğin modelin şirketi |
| OpenAI | OpenAI'dan bir anahtar | OpenAI |
| Anthropic | Claude Console'dan bir anahtar. Claude.ai aboneliği burada işe yaramaz | Anthropic |
| Gemini | Google'dan bir anahtar | Google |
| Ollama | Kendi bilgisayarında Ollama programı. Anahtar gerekmez | Bilgisayarındaki Ollama programı |
| OpenAI-compatible | OpenAI ile aynı dili konuşan başka bir programın veya hizmetin adresi | O adresi çalıştıran kişi. Bu, senin bilgisayarın da olabilir |

### Hesap bağla

1. Yukarıdaki **YZ hesabı** düğmesine bas. **Hesaplar ve araçlar** penceresi açılır.
2. ChatGPT veya OpenRouter için **ChatGPT ile giriş yap** ya da **OpenRouter ile giriş yap** düğmesine bas. Tarayıcın açılır, girişi orada yaparsın.
3. Anahtarın varsa **API anahtarı veya yerel sunucu** bölümüne bak. Claude için **Claude · API anahtarı** düğmesine bas. Diğerleri için **Diğer sağlayıcılar** düğmesine bas ve listeden adını seç. Anahtarı **API anahtarı** kutusuna yapıştır. **Modelleri yükle** düğmesine basıp bir model seç ya da adını **Model kimliği** kutusuna yaz.
4. **Test et ve kaydet** düğmesine bas. Bu test yalnızca anahtarın ve modelin çalıştığına bakar, mesaj göndermez.

![Hesaplar ve araçlar penceresi: iki giriş düğmesi ve altında anahtar bölümü](../images/tr/ai-account.jpg)

**Profil ekle** bölümünden başka hesaplar da ekleyebilirsin. Bir hesabı silmek için **Kullanım ve hesaplar** bölümünü ve hesabın menüsünü aç. Oradaki seçeneğin adı **Oturumu kapat ve profili sil** ya da **Kayıtlı profili ve anahtarı sil** olur.

## Anahtarın nerede durur?

Anahtarların ve oturum bilgilerin Windows'un kimlik bilgileri deposunda durur. Windows, programların parolalarını orada saklar. Anahtar hiçbir zaman projene veya dışa aktardığın oyuna yazılmaz. Windows onu kabul etmezse REngine başka bir yere de kaydetmez.

Sohbete hiçbir zaman anahtar veya parola yazma.

REngine'de bir hesabı silsen de anahtar o hizmette durmaya devam eder. Artık ihtiyacın yoksa onu hizmetin sitesinden de sil.

## Kime, ne gönderilir?

Bir mesaj yalnızca **Gönder** düğmesine veya Enter tuşuna basınca gider. Bir projedeki ilk mesajdan önce REngine **Proje verilerini paylaş?** diye sorar ve nelerin gönderileceğini yazar. **İzin ver ve gönder** düğmesiyle bu proje ve bu hizmet için izin verirsin. İzin en geç REngine'i kapatınca biter. Daha erken de geri alabilirsin: Sağ üstteki dişliye tıkla, **Beceriler ve araçlar** bölümünü aç ve **Şimdi kaldır** düğmesine bas.

Mesajla birlikte YZ hizmetine şunlar gider:

- en fazla 4.096 karakterlik mesajın ve aynı sohbette bu hizmetle önceden yazıştıkların veya bunların kısa bir özeti,
- eklediysen sahnen: güneş ve en fazla 128 nesnenin adı, şekli, yeri, boyutu ve rengi,
- seçili nesne ve sabitlediğin en fazla 8 öğe,
- kullandığın becerinin metni, diğer becerilerinin adları ve kısa açıklamaları,
- Meshy ve Blender'ın hazır olup olmadığı,
- REngine'in her YZ'ye verdiği değişmez kurallar.

Model, resim ve ses dosyaların gitmez. Bilgisayarındaki klasör adları ve başka bir hizmetle yazıştıkların da gitmez. REngine bir hizmete modellerinin listesini ve kotandan ne kaldığını da sorar. Bunun için projen hakkında hiçbir şey göndermez.

Nelerin ekleneceğini sen seçersin. Sohbetteki “+ Sahne” düğmesi **Sohbete ekle** menüsünü açar. Orada **Sahne · ışık ve en fazla 128 nesne** ile **Geçerli seçimi izle** seçeneklerini açıp kapatır, istersen nesne sabitlersin.

| Ne zaman? | Kime gider? | Ne gider? |
|---|---|---|
| **Gönder** düğmesine basınca | Kullandığın hesabın YZ hizmetine | Yukarıdaki liste |
| Meshy'den model isteyince | Meshy'ye | Modeli anlattığın yazı |
| Blender kullanınca | Kimseye | Blender kendi bilgisayarında çalışır |
| Bir YZ programı bağlayınca | O programın şirketine | Programın projende okudukları |
| Bir odadayken | Odadaki kişilere | Proje. [Sohbetin ve anahtarların asla gitmez](room.tr.md#diğerleri-neyi-görür-neyi-asla-görmez) |

REngine sohbetlerini bu bilgisayarda, proje klasörünün dışında saklar. Klasörü birine verirsen sohbetlerin içinde olmaz.

## Sahneyi YZ ile değiştir

1. İstediğini yaz ve **Gönder** düğmesine bas. Shift + Enter yeni satıra geçer. Çok uzun süren bir yanıtı **Durdur** ile bitirirsin.
2. Yanıtta değişiklik varsa sahne bunları önizleme olarak gösterir. Bir yanıtta en fazla 64 değişiklik olabilir. **Farkları gör** hepsini sıralar.
3. Kalsın istiyorsan **Uygula**, istemiyorsan **Vazgeç** düğmesine bas. O zamana kadar projen olduğu gibi durur.
4. Sonradan beğenmedin mi? Ctrl+Z tuşlarına bas.

![Sohbette bir istek ve yanıtı, sahnede önizleme olarak dört fener, altta Uygula ve Vazgeç düğmeleri](../images/tr/ai-chat.jpg)

Bu resimde YZ'nin yerini kendi bilgisayarımızdaki küçük bir örnek program alıyor.

YZ yanılabilir veya seni yanlış anlayabilir. Uygulamadan önce önizlemeye bak. Öneri değil, yalnızca yanıt istiyorsan ayarlarda **Beceriler ve araçlar** bölümündeki **YZ araç işlemleri önerebilsin** seçeneğini kapat.

## Meshy ve Blender ile 3B modeller

Meshy, yazdığın tariften 3B model yapan bir internet hizmetidir. **YZ hesabı** düğmesine bas, **Meshy** bölümünü aç, **Meshy’ye bağlan** düğmesine bas ve sitesinde giriş yap. Anahtar gerekmez. Model yapmak ve üzerine doku eklemek Meshy kredisi harcar, indirmek de paketinden düşebilir. REngine bu adımların her birinden önce sana sorar.

Blender bir 3B programıdır. REngine onu senin bilgisayarında çalıştırır ve onunla basit şekiller yapar ya da bir modeli sadeleştirir. Bunun için hesap gerekmez, Blender'ın 4.2 veya daha yeni bir sürümü yeter. Aynı pencerede **Blender** bölümünü aç ve **Kurulumu denetle** düğmesine bas. Blender'da açık duran dosyan değişmez.

## Claude Code, Codex, Cursor veya Antigravity kullan

Bunlar kendi başına dört ayrı programdır. Onları kendi sitelerinden kurar ve orada giriş yaparsın. REngine bu programlarla açık projende birlikte çalışabilir: Program sahneye bakar ve değişiklik hazırlar, sen de REngine'de onaylarsın. REngine bunun için hesap veya anahtar istemez. Programın okudukları, oradaki hesabınla o programın şirketine gider.

1. Projeni aç. Sağ üstteki dişliye tıkla, **Hesaplar** bölümünü aç ve **YZ programları** yanındaki **Skill bağla** düğmesine bas. Bu düğmenin adı sonradan **YZ programlarını yönet** olur.
2. Programının yanındaki **Bağla** düğmesine bas. REngine proje klasörüne bir beceri ve “rengine” adında bir kayıt ekler. Önce yedek alır, diğer ayarlarına dokunmaz. **YZ programlarının erişimi** kendiliğinden açılır.
3. Programı proje klasöründe başlat. Nasıl yapacağın aşağıda yazıyor.
4. İsteğini programın sohbetine yaz. **İsteği kopyala** sana bir örnek verir.
5. Değişiklik REngine'de önizleme olarak görünür. Orada **Uygula** veya **Vazgeç** düğmesine bas.

![YZ programları penceresi: erişim seçeneği, bulunan programlar ve Bağla düğmesi](../images/tr/ai-programs.jpg)

Böyle bir programın önerisi şöyle görünür. Adı düğmelerin yanında durur. Resmi, Claude Code adını kullanan küçük bir örnek programla çektik.

![Claude Code adlı bir öneri: küçük oyunun yolunun kenarında dört fener, altta Uygula ve Vazgeç düğmeleri](../images/tr/ai-proposal.jpg)

Bağlantı yalnızca bu bilgisayarda çalışır. Başka bir bilgisayardan kullanılamaz, Windows da bunun için güvenlik duvarını sormaz.

### Bir program neler yapabilir?

**Bu projedeki izinler** bölümünde dört izin vardır. **Bağla** düğmesine bastıktan sonra hepsi açıktır.

| İzin | Program ne yapabilir? |
|---|---|
| **Bu projede çalışabilir** | Sahneyi, nesneleri ve dosya listesini okur |
| **Değişiklik öner** | Bir seferde en fazla 64 değişikliği önizleme olarak hazırlar |
| **Oyunu başlat ve dene** | Oyunu başlatır, durdurur ve oyuncuyu yönetir |
| **Dışa aktarmayı denetle** | [Dışa aktarmadan](export.tr.md) önce sorunları arar |

REngine programa komut satırı, başka dosyalar, parola veya internet vermez. Ama böyle bir program kendi başına daha fazlasını yapabilir, örneğin bilgisayarındaki dosyaları değiştirebilir. Bunu REngine'de değil, programın içinde ayarlarsın.

Bir program projene yalnızca proje klasörünün içindeki `incoming` klasöründen model, resim veya ses getirebilir. **Son istekler** bölümü, programların en son ne yaptığını gösterir.

### Claude Code

- REngine'in yazdığı dosyalar: `.mcp.json` ve `.claude/skills/rengine/SKILL.md`.
- Nasıl başlatırsın: **Komutu kopyala** düğmesine bas, bir terminal (komut yazılan pencere) aç ve komutu oraya yapıştır.
- Neyi onaylarsın: Claude Code “rengine” sunucusunu kullanıp kullanamayacağını bir kez sorar. İzin ver. `/mcp` yazarsan bağlantıyı görürsün.
- Ne denendi: Claude Code 2.1.357 kendisi bağlandı, beceriyi ve REngine'in 13 aracının hepsini buldu.

### Codex

- REngine'in yazdığı dosyalar: `.codex/config.toml` ve `.agents/skills/rengine/SKILL.md`.
- Nasıl başlatırsın: **Komutu kopyala** düğmesine bas, bir terminal aç ve komutu oraya yapıştır.
- Neyi onaylarsın: Codex klasöre güvenip güvenmediğini sorar. Onaylayana kadar REngine'i görmez. `/mcp` yazarsan bağlantıyı görürsün.
- Ne denendi: Codex 0.174.0 kendisi bağlandı, bir sahneyi okudu ve değişiklik hazırladı. Değişiklik uygulandı ve geri alındı. Editörün yerinde küçük bir deneme programı vardı.

### Cursor

- REngine'in yazdığı dosyalar: `.cursor/mcp.json` ve `.agents/skills/rengine/SKILL.md`.
- Nasıl başlatırsın: Proje klasörünü Cursor'da aç. **Komutu kopyala** sana bunun için bir komut verir.
- Neyi onaylarsın: Cursor'ın kenar çubuğunda “Customize” bölümünü aç, “rengine” kaydını bul ve etkinleştir.
- Ne denendi: Cursor 3.32.25 için dosyalar doğru yazıldı, kayıt doğrudan başlatılınca çalışıyor. Cursor'ın kendisinin bağlandığını henüz kimse görmedi.

### Antigravity

- REngine'in yazdığı dosyalar: `.agents/mcp_config.json` ve `.agents/skills/rengine/SKILL.md`.
- Nasıl başlatırsın: **Yolu kopyala** düğmesine bas ve bu klasörü Antigravity'de aç.
- Neyi onaylarsın: Antigravity klasöre güvenip güvenmediğini sorar. Onayla, sonra “Plugins › Installed › MCP Servers” altına bak. Antigravity editöründe bu yer “… › MCP Servers” altındadır.
- Ne denendi: Antigravity 2.42.0.0 beceriyi buldu ama bağlantıyı göstermedi, klasöre güvenildikten sonra bile. Kayıt doğrudan başlatılınca çalışıyor.

### Bir programın bağlantısını kaldır

**YZ programları** penceresini yeniden aç. Programın yanındaki **Kaldır…** düğmesine, sonra **Kaldır** düğmesine bas. Beceri ve “rengine” kaydı proje klasöründen silinir. Kendi ayarların ve sahnen kalır. Codex, Cursor ve Antigravity aynı beceri klasörünü kullanır. Bu klasör, üçünden sonuncusunu kaldırınca silinir.

Yalnızca ara vermek istiyorsan **YZ programlarının erişimi** seçeneğini kapat. O zaman hiçbir program bu editöre ulaşamaz.

### Program bağlanmıyorsa

- **Kurulu · Bağlı değil**: Programı proje klasöründe başlat ya da orada yeni bir sohbet aç. Sorduğunu onayla. **YZ programlarının erişimi** açık olmalı.
- **Onarım gerekiyor**: Kurulumun bir parçası eksik veya değişmiş. **Onar** düğmesine bas. Kendi ayarların kalır.
- **Kurulu · İzin yok**: Dosyalar projeyle birlikte geldi, örneğin bir arkadaşından. **İzin ver** düğmesine yalnızca bu programın burada çalışmasını istiyorsan bas.
- REngine'i yönetici olarak başlattıysan kapat ve normal şekilde aç. Yoksa program ona ulaşamaz.

## Henüz neler denenmedi?

Bu sürüm henüz gerçek bir YZ hizmeti veya Meshy hesabıyla denenmedi. Dört programın hiçbirinde gerçek bir sohbet de yapılmadı. Otomatik testler bu hizmetlerin yerine geçen küçük deneme sunucuları kullanır.
