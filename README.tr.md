<div align="center">

<img src="docs/rengine-logo.png" width="120" alt="REngine logosu, katlanmış kâğıttan bir sinek kuşu">

# REngine

[English](README.md)

</div>

REngine, Windows için ücretsiz bir programdır. Kod yazmadan küçük, üç boyutlu (3B) oyunlar yapmanı sağlar. Nesneleri fareyle sahneye yerleştirir, **Oynat** düğmesiyle oyununu dener ve onu tek bir dosya olarak arkadaşlarına gönderirsin. Programı Türkçe ya da İngilizce kullanabilirsin.

## [REngine'i Windows için indir](https://github.com/SametEge/REngine/releases/latest/download/REngine-Setup.exe)

**Gerekenler:** 64 bit Windows 10 (1809 veya daha yeni bir sürüm) ya da Windows 11 ve DirectX 12 veya Vulkan destekleyen bir ekran kartı. Ekran kartını bilmiyor musun? Kurulum programı ona bakar ve yetmezse söyler. Başka bir şey kurman da hesap açman da gerekmez.

REngine'in henüz ücretli bir imzası yok, bu yüzden tarayıcın ve Windows dosya için seni uyarabilir. Dosyayı bu sayfadan aldıysan yine de indir ve aç. Windows bilgisayarını koruduğunu söyleyen bir pencere gösterirse önce “Ek bilgi”, sonra “Yine de çalıştır” yazısına tıkla. [Önce dosyayı nasıl denetlersin?](#dosyayı-denetle)

[Kurulumsuz ZIP dosyası](https://github.com/SametEge/REngine/releases/latest/download/REngine-Portable.zip) · [SHA256SUMS](https://github.com/SametEge/REngine/releases/latest/download/SHA256SUMS) · [Bütün sürümler](https://github.com/SametEge/REngine/releases)

![REngine editörü: solda sahnenin listesi, ortada 3B dünya, sağda seçilen nesnenin yeri, boyutu ve rengi](docs/images/tr/editor.jpg)

## İlk oyunun

**Topla ve bitir** hazır gelen küçük bir oyundur. Altınlarının yerini değiştirir, bir altın daha eklersin. Sonra oynayıp kazanır, kendi modelini ekler ve oyunu arkadaşına gönderirsin. [Rehber](docs/guide/first-game.tr.md) her adımı ve ardından ne göreceğini anlatır.

| 1. Şablonu seç | 2. Bir altını taşı, yenisini ekle |
| --- | --- |
| ![Yeni proje sayfası: şablon seçili, ad yazılı, altın sayısı üç](docs/images/tr/first-game-1.jpg) | ![Editörde küçük bir ada, yolda sarı altınlar ve yeşil bir kapı](docs/images/tr/first-game-2.jpg) |
| 3. **Oynat** düğmesine bas ve altınları topla | 4. Kapıdan geç ve kazan |
| ![Oyun oynanırken: mavi top yolda, skor sahnenin üstünde](docs/images/tr/first-game-3.jpg) | ![Oyunun sonu: Kazandın yazısı ve tam skor](docs/images/tr/first-game-4.jpg) |

## Neler yapabilirsin?

| Ne istiyorsun? | REngine sana ne verir? | Rehber |
| --- | --- | --- |
| Bir dünya kurmak | Basit şekiller, güneş, renkler, gruplar, sahneler ve her adım için **Geri al** | [İlk oyunun](docs/guide/first-game.tr.md) |
| Kendi dosyalarını kullanmak | Modelleri (GLB, glTF), resimleri (PNG, JPEG) ve sesleri (WAV) pencereye sürüklersin | [Kendi modelini ekle](docs/guide/first-game.tr.md#8-kendi-modelini-ekle) |
| Yapay zekâdan yardım almak | Neyin değişeceğini sohbete yazar, önizlemeye bakar ve karar verirsin | [Yapay zekâ](docs/guide/ai.tr.md) |
| Yeni bir 3B model yapmak | Meshy'ye tarif edersin ya da kendi bilgisayarındaki Blender'a basit bir model yaptırırsın | [Meshy ve Blender ile modeller](docs/guide/ai.tr.md#meshy-ve-blender-ile-3b-modeller) |
| Sohbete bir iş öğretmek | Beceri, içinde talimatlar olan bir metindir. Onu ekler ve adıyla çağırırsın | [Beceriler](docs/guide/skills.tr.md) |
| Arkadaşlarınla birlikte yapmak | Aynı projede aynı anda çalışırsınız | [Odalar](docs/guide/room.tr.md) |
| Oyununu bitirmek | Arkadaşın için tek bir ZIP dosyası, Steam ya da Epic Games Store için bir klasör | [Dışa aktarma](docs/guide/export.tr.md) |
| REngine'i bilgisayarına göre ayarlamak | Ekran kartını, kaliteyi ve saniyedeki kare sayısını seçersin | [Sistem](docs/guide/system.tr.md) |

## Yapay zekâ kullanmak sana kalmış

REngine'de yapay zekâya kısaca “YZ” denir. Yapay zekâ yalnızca öneride bulunur. Projen ancak **Uygula** düğmesine basınca değişir, **Geri al** ile de eski hâline döner.

| | Ne gerekir? | Ne yaparsın? |
| --- | --- | --- |
| Yapay zekâ olmadan | Hesap da internet de gerekmez | Her şeyi elle kurar, oynar, kaydeder ve dışa aktarırsın |
| Bir hesapla | Bir yapay zekâ hizmetinden hesap veya anahtar ya da kendi bilgisayarında çalışan bir yapay zekâ, örneğin Ollama | Neyin değişeceğini sohbete yazarsın |
| Kendi yapay zekâ programınla | Bilgisayarında Claude Code, Codex, Cursor veya Antigravity | O programla konuşursun. O da REngine'de açık olan projede çalışır |
| Kendi becerinle | `SKILL.md` adlı bir metin dosyası ve sohbet için bir hesap | REngine'e sürükler ve sohbette kullanırsın |

Yapay zekâ hizmetleri yanıtları için ücret alabilir. REngine'in kendisinde hesap açılmaz ve hiçbir şey satılmaz. [Yapay zekâ rehberi](docs/guide/ai.tr.md) bilgisayarından nelerin çıktığını ve bunları kimin okuduğunu anlatır.

## Arkadaşlarınla birlikte yap

Yukarıdaki **Oda** düğmesine bas, bir oda aç ve bağlantıyı arkadaşlarına gönder. Herkes, diğerlerinin yaptığı değişikliği hemen görür. Kimin düzenleyebileceğine, kimin yalnızca izleyebileceğine sen karar verirsin.

Oda senin bilgisayarında çalışır, arada bir sunucu yoktur. Aynı ağdaki arkadaşların için bağlantı yeter. Başka yerdeki arkadaşların için özel bir ağ (VPN) ya da modeminde bir ayar gerekir. [Oda rehberi](docs/guide/room.tr.md) ikisini de anlatır.

## Oyununu gönder

**Dışa aktar** düğmesine bas. REngine hata arar, oyunu bir kez kendi kendine oynar ve tek bir ZIP dosyasına koyar. Arkadaşın dosyayı ayıklar ve oyunu başlatır. Bunun için REngine'i kurması, hesap açması ya da internete bağlanması gerekmez.

Steam ve Epic Games Store için, içinde yönergeler olan bir klasör alırsın. Onu kendi hesabınla sen yüklersin. [Dışa aktarma rehberi](docs/guide/export.tr.md) hepsini adım adım anlatır.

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

[Tam liste](docs/guide/system.tr.md#bilinen-sınırlar) her sınır için ne yapabileceğini söyler.

## Kaynak koddan derle

Bu bölüm geliştiriciler için. Git, Rust ve Visual Studio'nun C++ derleme araçları gerekir. [CONTRIBUTING.md](CONTRIBUTING.md) bunların nasıl kurulacağını, REngine'in nasıl derlenip test edileceğini ve Linux için neyi bilmen gerektiğini İngilizce anlatır.

## Mimari, katkı, lisans

- [REngine'in yapısı](docs/ARCHITECTURE.md): paketler, dosya biçimleri ve aralarındaki sınırlar (İngilizce).
- [Katkıda bulun](CONTRIBUTING.md): derleme, test, çeviri ve değişiklik gönderme (İngilizce).
- [Güvenlik açığı bildir](SECURITY.md) (İngilizce).

REngine ücretsizdir. [MIT Lisansı](LICENSE-MIT) ile [Apache Lisansı 2.0](LICENSE-APACHE) arasından istediğini seçebilirsin.
