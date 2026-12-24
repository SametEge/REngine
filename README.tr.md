<div align="center">

<img src="docs/rengine-logo.png" width="120" alt="REngine logosu, katlanmış kâğıttan bir sinek kuşu">

# REngine

[English](README.md)

</div>

REngine, Windows için ücretsiz bir programdır. Kod yazmadan küçük, üç boyutlu (3B) oyunlar yapmanı sağlar. Nesneleri fareyle sahneye yerleştirir, **Oynat** düğmesiyle oyununu dener ve onu tek bir dosya olarak arkadaşlarına gönderirsin. Programı Türkçe ya da İngilizce kullanabilirsin.

Oyun kurmak, oynamak ve dışa aktarmak için hesap da internet de gerekmez. İstersen yapay zekâ sana değişiklik önerir, arkadaşların da seninle aynı anda aynı dünyayı kurar.

![REngine editörü: solda sahnenin listesi, ortada 3B dünya, sağda seçilen nesnenin yeri, boyutu ve rengi](docs/images/tr/editor.jpg)

Bu sayfadaki bütün resimler programın gerçek görüntüleridir. Büyütmek için resme tıkla.

**Bu sayfada:** [İndir](#renginei-windows-için-indir) · [Neler yapabilirsin?](#neler-yapabilirsin) · [Editör](#editöre-bir-bakış) · [İlk oyunun](#i̇lk-oyunun) · [Kendi dünyan](#kendi-dünyanı-kur) · [Yapay zekâ](#yapay-zekâ-kullanmak-sana-kalmış) · [Birlikte yap](#arkadaşlarınla-birlikte-yap) · [Oyununu gönder](#oyununu-gönder) · [Tuşlar](#tuşlar-ve-kısayollar) · [Görüntü](#görüntü-ve-hız) · [Dosyayı denetle](#dosyayı-denetle) · [Bilinen sınırlar](#bilinen-sınırlar) · [Geliştiriciler için](#kaynak-koddan-derle)

## [REngine'i Windows için indir](https://github.com/SametEge/REngine/releases/latest/download/REngine-Setup.exe)

**Gerekenler:** 64 bit Windows 10 (1809 veya daha yeni bir sürüm) ya da Windows 11 ve DirectX 12 veya Vulkan destekleyen bir ekran kartı. Ekran kartını bilmiyor musun? Kurulum programı ona bakar ve yetmezse söyler. Başka bir şey kurman da hesap açman da gerekmez.

1. [REngine-Setup.exe](https://github.com/SametEge/REngine/releases/latest/download/REngine-Setup.exe) dosyasını indir, yaklaşık 26 MB. REngine'in henüz ücretli bir imzası yok, bu yüzden tarayıcın seni uyarabilir ve dosyayı saklamak isteyip istemediğini sorabilir. Dosyayı bu sayfadan aldıysan sakla.
2. Dosyayı aç. Windows da aynı nedenle, bilgisayarını koruduğunu söyleyen bir pencere gösterebilir. Önce “Ek bilgi”, sonra “Yine de çalıştır” yazısına tıkla. [Önce dosyayı nasıl denetlersin?](#dosyayı-denetle)
3. **Kur** düğmesine bas. “REngine hazır” yazısını görünce **REngine'i aç** düğmesine bas.

![REngine'in kurulum penceresi: klasör, iki seçenek ve kurma düğmesi](docs/images/tr/setup.jpg)

Kurulum yapmak istemiyor musun? [Kurulumsuz ZIP dosyasını](https://github.com/SametEge/REngine/releases/latest/download/REngine-Portable.zip) indir, tamamını ayıkla ve `rengine_editor.exe` dosyasını aç. Denetlemek için [SHA256SUMS](https://github.com/SametEge/REngine/releases/latest/download/SHA256SUMS) dosyası ve [bütün sürümler](https://github.com/SametEge/REngine/releases) de burada.

### Başlangıç sayfası

Programı açınca önce bu sayfa gelir. Yazılar başka bir dildeyse sol altta **Türkçe** düğmesine bas.

![Başlangıç sayfası: hoş geldiniz yazısı, ilk adımlar ve isteğe bağlı araçların listesi](docs/images/tr/welcome.jpg)

| Neye basarsın? | Karşına ne çıkar? |
| --- | --- |
| **Parkurla başla** | Hazır gelen küçük bir oyun. Başlamanın en iyi yolu budur |
| **Yeni proje** | Üç başlangıç: boş bir dünya, bu küçük oyun ya da ormanda bir kamp olan **Pine Ridge** |
| **Projelerim** | Daha önce üzerinde çalıştığın projeler |
| **Proje aç** | Bilgisayarının başka bir yerindeki proje klasörü |
| **Odaya katıl** | Seni davet eden arkadaşının projesi |

Sağdaki araçlar isteğe bağlıdır. Onları sonra da bağlayabilirsin, hiç bağlamasan da olur.

## Neler yapabilirsin?

| Ne istiyorsun? | REngine sana ne verir? | Rehber |
| --- | --- | --- |
| Bir dünya kurmak | Basit şekiller, güneş, renkler, gruplar, sahneler ve her adım için **Geri al** | [İlk oyunun](docs/guide/first-game.tr.md) |
| Kendi dosyalarını kullanmak | Modelleri (GLB, glTF), resimleri (PNG, JPEG) ve sesleri (WAV) pencereye sürüklersin | [Kendi modelini ekle](docs/guide/first-game.tr.md#8-kendi-modelini-ekle) |
| Yapay zekâdan yardım almak | Neyin değişeceğini sohbete yazar, önizlemeye bakar ve karar verirsin | [Yapay zekâ](docs/guide/ai.tr.md) |
| Yeni bir 3B model yapmak | Kredi harcayan bir internet hizmeti olan Meshy'ye tarif edersin ya da ücretsiz Blender programına kendi bilgisayarında basit bir model yaptırırsın | [Meshy ve Blender ile modeller](docs/guide/ai.tr.md#meshy-ve-blender-ile-3b-modeller) |
| Sohbete bir iş öğretmek | Beceri, içinde talimatlar olan bir metindir. Onu ekler ve adıyla çağırırsın | [Beceriler](docs/guide/skills.tr.md) |
| Arkadaşlarınla birlikte yapmak | Aynı projede aynı anda çalışırsınız | [Odalar](docs/guide/room.tr.md) |
| Oyununu bitirmek | Arkadaşın için tek bir ZIP dosyası, Steam ya da Epic Games Store için bir klasör | [Dışa aktarma](docs/guide/export.tr.md) |
| REngine'i bilgisayarına göre ayarlamak | Ekran kartını, kaliteyi ve saniyedeki kare sayısını seçersin | [Sistem](docs/guide/system.tr.md) |

## Editöre bir bakış

Her şey tek pencerede olur. Resimdeki sayılar, altındaki tabloya aittir.

![Editör: her bölümünün üzerinde 1 ile 8 arasında bir sayı var](docs/images/tr/editor-parts.jpg)

| | Bölüm | Ne işe yarar? |
| --- | --- | --- |
| 1 | **Projeler**, **Kaydet** | Projelerine döner ya da bu projeyi kaydedersin. Yazının yanındaki yıldız, kaydedilmemiş bir değişiklik olduğunu gösterir |
| 2 | **Geri al**, **Yinele**, **Düzenle**, **Oynat** | Bir adım geri veya ileri gider, oyun kurmak ile oynamak arasında geçiş yaparsın |
| 3 | **Dışa aktar**, **Oda**, **YZ hesabı** ve dişli | Oyunu bitirir, arkadaşlarınla çalışır, yapay zekâ bağlar ve ayarları açarsın |
| 4 | **Sahne** | Dünyandaki her şeyin listesi. Artı düğmesi yeni bir şey ekler, alttaki kutu nesneleri adıyla bulur |
| 5 | 3B görünüm | Dünyanın kendisi. **Taşı**, **Döndür** ve **Ölçek** ile seçtiğin nesneyi renkli tutamaçlarından çekerek değiştirirsin |
| 6 | **Özellikler** | Seçtiğin nesneyle ilgili her şey: yeri, boyutu, rengi, sesi ve oyundaki görevi |
| 7 | **Proje dosyaları** | Kendi modellerin, resimlerin ve seslerin. **İçe aktar** yeni bir dosya ekler |
| 8 | **Sohbet** | İstersen burada yapay zekâya yazarsın |

Etrafına fareyle bakarsın:

| Ne yaparsın? | Ne olur? |
| --- | --- |
| Bir nesneye tıkla | Nesne seçilir ve **Özellikler** onu gösterir |
| Bir nesneyi sürükle | Nesne zeminde yer değiştirir |
| Sağ fare tuşunu basılı tutup fareyi oynat | Görüntü döner |
| Tekerleği çevir | Görüntü yaklaşır veya uzaklaşır |
| Tekerleği basılı tutup fareyi oynat | Görüntü kayar |

Kayboldun mu? Sahnenin üstündeki kıvrık oka tıkla. Adı **Kamerayı sıfırla**.

## İlk oyunun

**Topla ve bitir** hazır gelen küçük bir oyundur. Onu değiştirir ve kendi oyunun yaparsın. [Rehber](docs/guide/first-game.tr.md) her adımı ve ardından ne göreceğini anlatır.

| 1. Şablonu seç | 2. Bir altını taşı, yenisini ekle |
| --- | --- |
| ![Yeni proje sayfası: şablon seçili, ad yazılı, altın sayısı üç](docs/images/tr/first-game-1.jpg) | ![Editörde küçük bir ada, yolda sarı altınlar ve yeşil bir kapı](docs/images/tr/first-game-2.jpg) |
| 3. **Oynat** düğmesine bas ve altınları topla | 4. Kapıdan geç ve kazan |
| ![Oyun oynanırken: mavi top yolda, skor sahnenin üstünde](docs/images/tr/first-game-3.jpg) | ![Oyunun sonu: Kazandın yazısı ve tam skor](docs/images/tr/first-game-4.jpg) |

1. **Parkurla başla** düğmesine bas ve **Topla ve bitir** seçeneğini seç. Bu düğme REngine yeniyken görünür, başka bir gün onun yerine **Yeni proje** düğmesine bas. Oyununa bir ad yaz ve **Proje oluştur** düğmesine bas.
2. Bir altını fareyle başka bir yere çek. Sonra solda **+ Toplanabilir ekle** düğmesine, ardından sağda **Kural ekle** düğmesine bas. Artık yeni altın da puan verir.
3. **Oynat** düğmesine bas. Topu W, A, S ve D ya da ok tuşlarıyla yürüt, koşmak için Shift'i basılı tut. İstersen topun gitmesini istediğin yere de tıklayabilirsin.
4. Bütün altınları topla ve yeşil kapıdan geç. “Kazandın!” yazısını ve skorunu görürsün. Esc tuşuna basınca her şey eski yerine döner.
5. **Kaydet** düğmesine bas. Başka bir gün oyununu başlangıç sayfasında **Projelerim** altında bulursun.

Az önce bir kural kullandın. Oyunlar kurallarla doludur ve çoğu kural aynı üç parçadan oluşur:

| Parça | Altının kuralı ne der? |
| --- | --- |
| Olay | Oyuncu altına değer |
| Koşul | Altın henüz toplanmamıştır |
| Eylem | Altın kaybolur ve skor artar |

## Kendi dünyanı kur

- **Şekiller:** **Sahne** yazısının yanındaki artı düğmesi küp, küre, silindir, koni veya düzlem ekler. En üstteki resimde gördüğün kampın tamamı böyle şekillerden yapıldı.
- **Renkler:** Bir nesne seç ve **Özellikler** bölümünde bir renge tıkla.
- **Güneş:** Her sahnede bir güneş vardır. Herhangi bir nesneyi seç, **Özellikler** içinde **Bileşen ekle** başlığını bul ve **Yönlü ışık** kutusunu işaretle. Artık güneşin parlaklığını, yönünü ve yüksekliğini ayarlayabilirsin. Güneş alçalınca akşam olur.
- **Gruplar:** Birçok nesneyi Ctrl + G ile tek bir grupta topla. Böylece koca bir çadırı tek seferde taşırsın.
- **Görevler:** Her nesne oyuncu, bitiş ya da toplanacak bir şey olabilir. Bunların düğmeleri **Özellikler** bölümündedir.
- **Sahneler:** Bir projede en fazla 32 sahne olabilir. Dışa aktarılan oyuna yıldızlı (★) sahne girer.
- **Hatalar:** **Geri al** son 128 adımı hatırlar.

### Kendi modellerin, resimlerin ve seslerin

Bir dosyayı Dosya Gezgini'nden sahneye sürükle. “Buraya yerleştir” yazısını görünce bırak. Bu mavi kristal oyuna böyle geldi. Dosyası artık sol alttaki listede duruyor.

![Oyunun yolunun yanında mavi bir kristal ve projenin listesinde dosyası](docs/images/tr/import.jpg)

| Dosyan | Nereye bırakırsın? | Hangi dosyalar olur? | En fazla ne kadar olabilir? |
| --- | --- | --- | --- |
| 3B model | Sahnede istediğin yere | GLB ya da her şeyi tek dosyada taşıyan glTF | 64 MB |
| Resim | Bir nesnenin üstüne. Resim onu boya gibi kaplar | PNG, JPEG | 4096 × 4096 piksel |
| Ses | Bir nesnenin üstüne. Oyun başlayınca çalar | 16 bit WAV | 16 MB |

Modelin yok mu? [Bizim kristalimizi](crates/rengine_runtime/tests/fixtures/Kristal.gltf) aç ve sayfasında “Download raw file” düğmesine bas. Başka tür dosyalar için ne yapabileceğin [sınırların listesinde](docs/guide/system.tr.md#dosyalar-ve-projeler) yazıyor.

## Yapay zekâ kullanmak sana kalmış

REngine'de yapay zekâya kısaca “YZ” denir. Yapay zekâ yalnızca öneride bulunur. Projen ancak **Uygula** düğmesine basınca değişir, **Geri al** ile de eski hâline döner.

| | Ne gerekir? | Ne yaparsın? |
| --- | --- | --- |
| Yapay zekâ olmadan | Hesap da internet de gerekmez | Her şeyi elle kurar, oynar, kaydeder ve dışa aktarırsın |
| Bir hesapla | Bir yapay zekâ hizmetinden hesap veya anahtar ya da kendi bilgisayarında çalışan bir yapay zekâ, örneğin Ollama | Neyin değişeceğini sohbete yazarsın |
| Kendi yapay zekâ programınla | Bilgisayarında Claude Code, Codex, Cursor veya Antigravity | O programla konuşursun. Program, REngine'de açık olan projede çalışır |
| Kendi becerinle | `SKILL.md` adlı bir metin dosyası ve sohbet için bir hesap | REngine'e sürükler ve sohbette kullanırsın |

Yapay zekâ hizmetleri yanıtları için ücret alabilir. REngine'in kendisinde hesap açılmaz ve hiçbir şey satılmaz.

Bu sürüm henüz gerçek bir yapay zekâ hesabıyla denenmedi. Aşağıdaki resimlerde yapay zekânın yerini kendi bilgisayarımızdaki küçük örnek programlar alıyor. Pencereler, önizlemeler ve düğmeler gerçek.

### İsteğini sohbete yaz

Yukarıdaki **YZ hesabı** düğmesine bas ve bir hesap ya da anahtar bağla. REngine ChatGPT, OpenRouter, OpenAI, Anthropic, Gemini, Ollama ve OpenAI gibi çalışan başka hizmetlerle konuşabilir. [Bu tablo](docs/guide/ai.tr.md#hesap-ne-işe-yarar) her biri için ne gerektiğini söyler.

![Hesaplar ve araçlar penceresi: iki giriş düğmesi ve altında anahtar bölümü](docs/images/tr/ai-account.jpg)

1. Ne istediğini sohbete yaz ve **Gönder** düğmesine bas.
2. Sahne, değişiklikleri önizleme olarak gösterir. **Farkları gör** hepsini tek tek sıralar.
3. Kalsın istiyorsan **Uygula**, istemiyorsan **Vazgeç** düğmesine bas.

![Sohbette bir istek ve yanıtı, sahnede önizleme olarak dört fener, altta Uygula ve Vazgeç düğmeleri](docs/images/tr/ai-chat.jpg)

Burada biri yolun kenarına dört fener ve akşam ışığı istedi. Öneride 17 değişiklik var, tek tıkla hepsi kalır ya da gider. Bir yanıtta en fazla 64 değişiklik olabilir.

### Kendi yapay zekâ programını kullan

Claude Code, Codex, Cursor ve Antigravity kendi başına dört ayrı programdır. Bunlardan biri, REngine'de açık olan projede çalışabilir. REngine bunun için anahtar istemez.

1. Sağ üstteki dişliye tıkla, **Hesaplar** bölümünü aç ve **Skill bağla** düğmesine bas.
2. Programının yanındaki **Bağla** düğmesine bas.
3. Programı projenin klasöründe başlat ve ona ne istediğini yaz.

![YZ programları penceresi: erişim seçeneği, bulunan programlar ve Bağla düğmesi](docs/images/tr/ai-programs.jpg)

Değişiklik, programın adıyla birlikte REngine'de görünür. Yine sen **Uygula** ya da **Vazgeç** ile karar verirsin.

![Claude Code adlı bir öneri: küçük oyunun yolunun kenarında dört fener, altta Uygula ve Vazgeç düğmeleri](docs/images/tr/ai-proposal.jpg)

Programın neler yapabileceğini de sen seçersin: projeyi okumak, değişiklik önermek, oyunu denemek ve dışa aktarmayı denetlemek. Denemelerimizde Claude Code ve Codex, REngine'i bulup bağlandı. Cursor ve Antigravity'nin bağlandığını ise henüz kimse görmedi. [Rehberde](docs/guide/ai.tr.md#claude-code-codex-cursor-veya-antigravity-kullan) dördü için de adımlar var.

### Beceriyle sohbete iş öğret

Beceri, sohbete bir işin nasıl iyi yapılacağını anlatan bir metin dosyasıdır. Başkasının yazdığı bir beceriyi alabilir ya da Not Defteri gibi bir programla kendin yazabilirsin.

Beceriyi pencereye sürükle. REngine onu eklemeden önce sana neler önerebileceğini gösterir. Beceri program çalıştıramaz, internete çıkamaz ve parolaları göremez.

![Bir becerinin önizlemesi: yazarı, neler önerebileceği ve Beceriyi ekle düğmesi](docs/images/tr/skill-preview.jpg)

**Beceriyi ekle** düğmesine bastıktan sonra onu sohbette eğik çizgi ve adıyla çağırırsın:

```text
/cozy-camp Sahnenin ortasına kur. Gün ışığı kalsın.
```

![Sohbette becerinin çağrılması, sahnede önizleme olarak ateşi, oturakları ve üç ağacıyla bir kamp](docs/images/tr/skill-chat.jpg)

Bu beceri, [senin de alabileceğin bir örnektir](docs/examples/skill/SKILL.md). [Beceri rehberi](docs/guide/skills.tr.md) kendi becerini nasıl yazacağını gösterir.

### Bilgisayarından neler çıkar?

| Ne zaman? | Kime gider? | Ne gider? |
| --- | --- | --- |
| Oyun kurar, oynar, kaydeder veya dışa aktarırken | Kimseye | Her şey bilgisayarında kalır |
| Sohbette **Gönder** düğmesine basınca | Bağladığın yapay zekâ hizmetine | Mesajın ve o ana kadarki konuşman. Eklediysen sahnen: adlar, şekiller, yerler, boyutlar ve renkler. Kullandığın beceri, diğer becerilerinin de adları ve kısa açıklamaları |
| Bir yapay zekâ programı bağlayınca | O programın şirketine | Programın projende okudukları |
| Meshy'den model isteyince | Meshy'ye | Modeli anlattığın yazı |
| Bir odadayken | Odadaki kişilere | Proje. Sohbetin ve anahtarların asla gitmez |

Bir projedeki ilk mesajdan önce REngine nelerin gönderileceğini gösterir ve sana sorar. Anahtarlarını Windows saklar, projenin veya biten oyunun içinde asla bulunmazlar. Tam liste [yapay zekâ rehberinde](docs/guide/ai.tr.md#kime-ne-gönderilir) yazıyor.

## Arkadaşlarınla birlikte yap

1. Yukarıdaki **Oda** düğmesine bas ve adını yaz. **Ağımdaki bilgisayarlar** seçeneğini seç ve **Odayı aç** düğmesine bas.
2. **Davet et** bölümünü aç ve yeni gelenin ne yapabileceğini seç: **Düzenleyebilir** ya da **Yalnızca izleyebilir**. Altında bağlantının ne kadar süre çalışacağını ve kaç kişiyi içeri alacağını seçersin.
3. **Bağlantı oluştur ve kopyala** düğmesine bas ve bağlantıyı arkadaşına gönder.
4. Arkadaşında da REngine'in aynı sürümü olmalı. Bağlantıya tıklamak bir işe yaramaz. Bu yüzden arkadaşın onu kopyalar, başlangıç sayfasında **Odaya katıl** düğmesine basar, bağlantıyı yapıştırır, adını yazar ve **Katıl** düğmesine basar.

![Davet et bölümü: yeni gelenin yetkisi, bağlantının süresi ve bağlantıyı kopyalama düğmesi](docs/images/tr/room-invite.jpg)

Bu oda yalnızca resim için, tek bir bilgisayara açıldı. Sarı yazı bu yüzden orada. **Ağımdaki bilgisayarlar** seçeneğini seçersen onu görmezsin.

Artık herkes, diğerlerinin yaptığı değişikliği hemen görür. Bu resimde Elif çadırı seçmiş, bu yüzden adı çadırın üstünde duruyor.

![Aynı sahnede iki kişi: Odadakiler kartı ve çadırın üstünde Elif adı](docs/images/tr/room-together.jpg)

- Ctrl + Z yalnızca senin değişikliklerini geri alır, diğerlerininkini asla.
- İki kişi aynı anda aynı şeyi değiştirirse bir kart hangisinin kalacağını sorar.
- Davet bağlantısı parola gibidir: Elinde olan içeri girer. Onu sonradan geri çekebilirsin.

Oda senin bilgisayarında çalışır, arada bir sunucu yoktur. Aynı ağdaki arkadaşların için bağlantı yeter. Başka yerdeki arkadaşların için özel bir ağ (VPN) ya da modeminde bir ayar gerekir. [Oda rehberi](docs/guide/room.tr.md) ikisini de anlatır.

Bu resimler için tek bir bilgisayarda iki editör çalıştı. İki bilgisayar arasında henüz kimse oda denemedi, bu yüzden projenin bir kopyasıyla başla.

## Oyununu gönder

**Dışa aktar** düğmesine bas, oyunun nereye gideceğini seç ve **Kaydet ve denetle** düğmesine bas. Her şey zaten kayıtlıysa denetim kendiliğinden başlar. REngine eksik dosyaları, bozuk bağlantıları ve özel bilgileri arar. Otomatik bir oyuncu da oyununu bir kez dener.

![Dışa aktarma penceresi: üç hedef ve denetimin sonuçları](docs/images/tr/export-check.jpg)

Sonra bu pencerede **Dışa aktar** düğmesine bas. REngine her şeyi tek bir ZIP dosyasına koyar, biten oyunu bir kez başlatır ve dener.

![Biten dışa aktarma: oyunun boyutu ve Klasörde göster düğmesi](docs/images/tr/export-ready.jpg)

Arkadaşın ZIP dosyasına sağ tıklar, “Tümünü ayıkla” seçeneğini seçer ve yeni klasörde oyunun adını taşıyan programı açar. Bunun için REngine'i kurması, hesap açması ya da internete bağlanması gerekmez:

![Biten oyun kendi penceresinde: üstte skor, altta tuşlar](docs/images/tr/game.jpg)

Windows, REngine için sana gösterdiği uyarıyı arkadaşına da gösterir. Ona ne söyleyebileceğini [burada](docs/guide/export.tr.md#arkadaşın-windowsta-ne-görür) bulursun.

Steam ve Epic Games Store için, içinde yönergeler olan bir klasör alırsın. Onu kendi hesabınla sen yüklersin. İki mağaza da sözleşme ve kişisel bilgi ister, Steam ayrıca her oyun için ücret alır. Reşit değilsen bunu bir yetişkinle birlikte yap. [Dışa aktarma rehberi](docs/guide/export.tr.md) hepsini adım adım anlatır.

## Tuşlar ve kısayollar

Editörde:

| Tuş | Ne yapar? |
| --- | --- |
| Ctrl + S | Kaydeder |
| Ctrl + Z, Ctrl + Y | Bir adımı geri alır, geri alınanı yineler |
| Ctrl + C, Ctrl + V | Seçili nesneyi kopyalar, kopyayı yapıştırır |
| Ctrl + D | Seçili nesnenin bir eşini yapar |
| Ctrl + G, Ctrl + Shift + G | Grup yapar, grubu çözer |
| Sahnenin listesinde Ctrl + tık | Birden çok nesne seçer |
| Del | Seçili nesneyi siler |
| F | Seçili nesnenin yanına gider |
| W A S D | Fare sahnenin üzerindeyken sahnede gezdirir. E yükseltir, Q alçaltır, Shift hızlandırır |
| Shift + Enter | Sohbette yeni satıra geçer. Tek başına Enter mesajı gönderir |
| Ctrl + , | Ayarları açar |
| Esc | Oyunu durdurur ve kurmaya döner |

Oyunda:

| Tuş | Ne yapar? |
| --- | --- |
| W A S D veya ok tuşları | Hareket ettirir |
| Shift | Koşturur |
| Boşluk | Oyuncu bir karakterse zıplatır |
| Sol fare düğmesi | Tıklanan yere götürür |
| Sağ fare düğmesi | Kamerayı döndürür |
| Fare tekerleği | Yaklaştırır veya uzaklaştırır |
| Esc | Biten oyunda menüyü açar |
| F11 | Biten oyunu tam ekran yapar |

## Görüntü ve hız

Dişliye tıkla ve **Grafik** bölümünü aç. Bu sayfa REngine'in hangi ekran kartını kullandığını ve ne kadar hızlı çizdiğini gösterir. FPS, bir saniyede çizilen görüntü sayısıdır. Ne kadar yüksekse hareketler o kadar akıcı olur.

![Ayarlar içindeki Grafik sayfası: kullanılan ekran kartı, ölçülen sayılar ve dört kalite basamağı](docs/images/tr/graphics.jpg)

REngine bilgisayarın için bir kalite önerir. Sahne yavaşsa daha düşük bir kalite seç ya da **Çözünürlük** ayarını küçült. Yeni bir ekran kartı veya **Grafik arabirimi** bozuk bir görüntü verirse biraz bekle: Sen yanıt vermezsen eskisi geri gelir.

Bu sayıları ayrı bir ekran kartıyla değil, AMD Ryzen 5 7500X3D işlemcinin içindeki küçük grafik birimiyle ölçtük:

| Ne çizildi? | Görüntünün boyutu | FPS |
| --- | --- | --- |
| **Pine Ridge** kampı, 83 nesne | 1600 × 900 | 302 |
| Hareket eden 2.988 nesne, **Düşük** kalite | 1920 × 1080 | 178 |
| Hareket eden 2.988 nesne, **Orta** kalite | 1920 × 1080 | 133 |
| Hareket eden 2.988 nesne, **Yüksek** kalite | 1920 × 1080 | 108 |
| Hareket eden 2.988 nesne, **En yüksek** kalite | 1920 × 1080 | 57 |

Bu görüntüleri bir test programı Direct3D 12 ile ve pencere açmadan çizdi. Bütün panelleriyle editörün hızı ölçülmedi. [Diğer sayılar](docs/guide/system.tr.md#ne-kadar-hızlı)

## Dosyayı denetle

Windows seni REngine'in imzası olmadığı için uyarır. İmza ücretlidir ve Windows'a programı kimin yaptığını söyler. Uyarı, Windows'un virüs bulduğu anlamına gelmez. Dosyanın bu sayfadakiyle aynı olduğunu kendin denetleyebilirsin:

1. Dosyanın bulunduğu klasörü aç, üstteki adres satırına tıkla, `powershell` yaz ve Enter'a bas.
2. `Get-FileHash .\REngine-Setup.exe` yaz ve Enter'a bas.
3. [SHA256SUMS](https://github.com/SametEge/REngine/releases/latest/download/SHA256SUMS) dosyasını aç ve aynı dosya adının yanındaki uzun sayıyla karşılaştır. Büyük küçük harf fark etmez.

Sayılar farklıysa dosyayı açmadan sil ve yeniden indir. Sayıların aynı olması, dosyanın bozulmadan geldiğini gösterir. Onu kimin yaptığını kanıtlamaz, bu yüzden REngine'i yalnızca bu sayfadan al. Windows dosyayı tamamen engellerse onun için hiçbir korumayı kapatma.

## Bilinen sınırlar

- REngine henüz çok yeni. Şimdiye kadar tek bir bilgisayarda denendi: Windows 11, GeForce RTX 5070 ve AMD işlemcinin içindeki grafik birimi. Yeni kurulmuş bir Windows'ta ya da başka ekran kartlarıyla henüz kimse denemedi.
- Dışa aktarılan bir oyunu ikinci bir bilgisayarda, bir odayı da iki bilgisayar arasında henüz kimse denemedi. Bu sürümün yapay zekâ bölümü gerçek bir hesapla ya da Claude Code, Codex, Cursor veya Antigravity'de gerçek bir sohbetle henüz denenmedi.
- Oyunlar yürümek, bir şeyler toplamak ve bitişe ulaşmak üzerine kurulu. Henüz kendi kurallarını yazamazsın. Nesneler düşmez ve yuvarlanmaz.
- Dışa aktarılan oyunda tek bir sahne olur ve oyun yalnızca Windows'ta çalışır. REngine'in de macOS veya Linux sürümü yok.
- REngine kendini güncellemez. Yeni sürümü buradan indirirsin, projelerin yerinde kalır.

[Tam liste](docs/guide/system.tr.md#bilinen-sınırlar) her sınır için ne yapabileceğini söyler. Bir şey çalışmıyor ya da eksik mi? [Bize yaz](https://github.com/SametEge/REngine/issues/new/choose).

## Kaynak koddan derle

Bu bölüm geliştiriciler için. REngine, Rust diliyle yazıldı. Git, Rust ve Visual Studio'nun C++ derleme araçları gerekir:

```powershell
git clone https://github.com/SametEge/REngine.git
cd REngine
cargo build --workspace --locked
cargo run --locked -p rengine_editor
```

[CONTRIBUTING.md](CONTRIBUTING.md) araçların nasıl kurulacağını, REngine'in nasıl test edileceğini ve Linux için neyi bilmen gerektiğini İngilizce anlatır.

## Mimari, katkı, lisans

- [REngine'in yapısı](docs/ARCHITECTURE.md): paketler, dosya biçimleri ve aralarındaki sınırlar (İngilizce).
- [Katkıda bulun](CONTRIBUTING.md): derleme, test, çeviri ve değişiklik gönderme (İngilizce).
- [Güvenlik açığı bildir](SECURITY.md) (İngilizce).

REngine'in becerilerindeki, yapay zekâ bağlantılarındaki, logolarındaki ve arayüzündeki eksikleri bulan [Mustafa](https://github.com/mustafaeneskayaeng)'ya teşekkürler.

REngine ücretsizdir. [MIT Lisansı](LICENSE-MIT) ile [Apache Lisansı 2.0](LICENSE-APACHE) arasından istediğini seçebilirsin.
