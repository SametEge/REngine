# Beceriler

[English](skills.md)

Beceri, sohbete bir işin nasıl iyi yapılacağını anlatan bir metindir, örneğin sıcacık bir kamp yerinin nasıl kurulacağını. İnsanlar beceri yazıp birbirleriyle paylaşır. Bu rehber bir beceriyi nasıl ekleyeceğini, kullanacağını ve kendin nasıl yazacağını gösterir.

Beceri program çalıştıramaz, internete çıkamaz ve parolaları göremez. Bir beceriden gelen değişiklik de yalnızca öneridir. YZ'nin bütün önerileri gibi, sen **Uygula** düğmesine basana kadar bekler.

Becerileri hesap olmadan ekleyip okuyabilirsin. Sohbette kullanmak için bir [YZ hesabı](ai.tr.md) gerekir.

## Beceri ekle

1. Projeni aç. Beceriyi Dosya Gezgini'nden REngine penceresine sürükle. Bu, `SKILL.md` adlı bir dosya, içinde bu dosya olan bir klasör ya da `.zip` veya `.skill` ile biten bir dosya olabilir. Her seferinde tek beceri bırak.
2. REngine sana beceriyi gösterir. Henüz hiçbir şey kurulmamıştır. **Neler önerebilir** bölümünü, varsa **Dikkat edilecekler** bölümünü de oku. **Metnin tamamı** her kelimesini gösterir.
3. **Beceriyi ekle** düğmesine bas. Gördüğün hoşuna gitmediyse **Vazgeç** düğmesine bas.

![Bir becerinin önizlemesi: yazarı, neler önerebileceği ve Beceriyi ekle düğmesi](../images/tr/skill-preview.jpg)

Sürüklemeden de olur: Sohbette **Beceriler** menüsünü aç, **Beceri ekle…** seçeneğine, sonra **Dosya seç…** veya **Klasör seç…** düğmesine bas.

**Dikkat edilecekler** bölümü programlardan, web adreslerinden, parola veya anahtarlardan söz eden cümleleri, gizli notları ve sohbetin kurallarını değiştirmeye çalışan cümleleri gösterir. Böyle bir beceri her zaman kötü değildir. Bu cümleleri oku ve beceriyi yalnızca yazan kişiye güveniyorsan ekle.

Pakette program, betik veya resim varsa REngine bunları listeler ama kurmaz.

## Beceriyi sohbette kullan

Önce eğik çizgi, sonra becerinin adını ve isteğini yaz:

```text
/cozy-camp Gölün yanına kur
```

- Adı yazarken REngine öyle başlayan becerileri gösterir. Tab tuşu adı tamamlar.
- Beceri sonraki mesajlarına da yol gösterir. Adı yazı kutusunun üstünde durur. Oraya tıklarsan beceri sohbetten çıkar.
- Eğik çizgi olmadan da yazabilirsin. Becerilerinden biri yazdıklarına uyuyorsa REngine adını “bu mesaja uygun olabilir” diyerek gösterir. Yalnızca tıklarsan kullanılır.
- Bir sohbet aynı anda tek beceri kullanır.
- Her mesajında hangi becerinin hangi sürümünün gönderildiğini görürsün.

![Sohbette becerinin çağrılması, sahnede önizleme olarak ateşi, oturakları ve üç ağacıyla bir kamp](../images/tr/skill-chat.jpg)

Bu kamp, [bu rehberin örneğinden](../examples/skill/SKILL.md) geliyor. Yanıtı gerçek bir YZ değil, kendi bilgisayarımızdaki küçük bir örnek program verdi.

## Kapat, güncelle, geri dön, kaldır

Sohbette **Beceriler** menüsünü aç, **Becerileri yönet…** seçeneğine bas ve bir beceriye tıkla.

- Adın yanındaki düğmede **Açık** veya **Kapalı** yazar. Kapalı bir beceri sohbette önerilmez.
- **Neler önerebilir** izinlerini sıralar. Her izni ayrı ayrı kapatabilirsin.
- **Güncelle** yeni bir sürüm alır: **Dosyadan…** veya **Klasörden…**. REngine önce **Neler değişiyor** bölümünü gösterir, sonra **Beceriyi güncelle** düğmesine basarsın. Yenisinde başka bir yazar varsa REngine bunun yerine **Kurulu beceri değiştirilsin mi?** diye sorar, çünkü aynı adı taşıyan bambaşka bir beceri olabilir.
- **Saklanan sürümler** en fazla 10 sürüm tutar. **Geri dön…** da bir şey olmadan önce sana farkı gösterir.
- **Kaldır…** beceriyi ve saklanan sürümlerini bu projeden siler. Bu geri alınamaz. Eklediğin dosya veya klasör yerinde kalır.

## Kendi becerini yaz

Bunun için özel bir program gerekmez, Not Defteri gibi bir yazı programı yeter.

1. Becerinin adıyla bir klasör aç, örneğin `snow-day`.
2. İçine `SKILL.md` adında bir metin dosyası koy.
3. Dosyaya iki `---` satırı arasındaki başlıkla başla. Altına YZ'nin ne yapacağını kendi cümlelerinle yaz.
4. Klasörü REngine'e sürükle ve önizlemeye bak.

Aşağıdaki eksiksiz bir beceridir. Kopyalayabilirsin:

```markdown
---
name: snow-day
description: Sahneyi bir kış gününe çevirir. Beyaz zemin, ağaçlarda kar ve açık mavi ışık.
allowed-tools: spawn_entity set_material set_lighting
metadata:
  version: "1.0"
  author: Senin adın
---

# Kar günü

1. Zemine 0.80, 0.85, 0.90 rengini ver.
2. Her ağacın tepesine beyaz ve yassı bir koni koy.
3. Güneşi alçalt ve ona açık mavi bir renk ver.

Neyi değiştirdiğini tek cümleyle söyle.
```

Daha uzunu [bu rehberin örneğidir](../examples/skill/SKILL.md). Ateşi, oturakları ve ağaçlarıyla bir kamp yeri kurar, metni İngilizcedir. Sayfasında “Download raw file” düğmesine bas, sonra dosyayı REngine'e sürükle. Adı `SKILL.md` olarak kalmalı. Dosya yerine içinde durduğu klasörü seçersen REngine klasörle becerinin adının farklı olduğunu söyler. Bunun zararı yoktur.

### Başlık satırları

| Satır | Gerekli mi? | Ne yazılır? |
|---|---|---|
| `name` | evet | Sohbetteki adı, 1 ile 64 karakter arası: a'dan z'ye küçük İngilizce harfler, rakamlar ve aralarda tek kısa çizgi |
| `description` | evet | Becerinin ne yaptığı ve ne zaman işe yaradığı, 1 ile 1.024 karakter arası. REngine mesajlarını bununla karşılaştırır |
| `allowed-tools` | hayır | Becerinin neler önerebileceği, kelimelerin arasında boşlukla |
| `metadata` altında `version` | hayır | Sürüm numaran, en fazla 32 karakter |
| `metadata` altında `author` | hayır | Adın, en fazla 60 karakter. REngine bunu denetleyemez ve yanına “doğrulanmadı” yazar |
| `license` | hayır | Başkalarının beceriyle neler yapabileceği, en fazla 120 karakter |
| `compatibility` | hayır | Hangi program için yazıldığı, en fazla 500 karakter |

`allowed-tools` satırında şu kelimeler olabilir:

| Kelime | Neye izin verir? |
|---|---|
| `spawn_entity` | **Nesne ekleme** |
| `update_transform` | **Nesneleri taşıma, döndürme ve ölçekleme** |
| `set_material` | **Renkleri değiştirme** |
| `set_lighting` | **Güneşi değiştirme** |
| `delete_entity` | **Nesne silme** |
| `meshy_generate` | **Meshy modeli isteme · Kredi harcar** |
| `blender_model` | **Blender modeli isteme · Bu bilgisayarda** |

Hiçbirini yazmazsan beceri ilk dördünü alır. Başka programlara ait kelimeler sorun olmaz: REngine onları listeler ve karşılığında bir şey vermez.

### Metin için ipuçları

- Kısa cümleler yaz ve sayı ver. Sahnede bir birim bir metredir.
- YZ küp, küre, silindir, koni ve düzlem ekleyebilir.
- Bir yanıtta en fazla 64 değişiklik olabilir. Renkli bir nesne bunlardan ikisini kullanır.
- Yer yoksa veya bir şey eksikse YZ'nin ne yapacağını da yaz.

## Nelere izin yok?

Beceri, REngine'in kendisine gereken bir adı alamaz, örneğin `help`, `settings`, `scene`, `meshy` veya `blender`. Ad `rengine-` ile de başlayamaz.

| Ne? | En fazla |
|---|---|
| `SKILL.md` dosyası | 64 KB, başlığı 16 KB |
| Diğer metin dosyalarının her biri | 256 KB |
| Bir becerinin bütün metinleri | 1 MB |
| `.zip` veya `.skill` dosyası | 16 MB, açılmış hâli 64 MB |
| İçindeki dosya ve klasörler | Toplam 512 tane |
| Bir projedeki beceriler | Toplam 32 tane |

REngine yalnızca metinleri kurar, örneğin `.md`, `.txt`, `.json`, `.csv` ve `.yaml` dosyalarını. Ek dosyalar YZ'ye ancak `SKILL.md` içindeki metinde adları geçiyorsa gider. Bir mesajla en fazla 96 KB gider. Sığmayan dosyaların yalnızca adları gider.

## Becerilerin nerede durur?

Beceri, tek bir bilgisayardaki tek bir projeye aittir. REngine onu proje klasöründe değil, Windows kullanıcı klasöründe saklar. Bu yüzden dışa aktardığın oyuna veya bir odaya girmez. Başkasından gelen bir proje klasörü de yanında beceri getiremez. Başka bir bilgisayarda beceriyi yeniden eklersin.

Ekleme, güncelleme, eski sürüme dönme ve kaldırma REngine penceresinde denendi. Otomatik testler de bunlara bakar, bu rehberin örneği onlardan biridir. Bir beceriyle ve gerçek bir YZ hesabıyla henüz sohbet edilmedi.
