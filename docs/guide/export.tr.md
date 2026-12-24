# Projeni oyuna dönüştür

[English](export.md)

Dışa aktarınca projen kendi başına çalışan bir program olur. Arkadaşların onu REngine olmadan oynar. Bu rehber projeni nasıl denetleyeceğini, oyunu arkadaşına nasıl göndereceğini, arkadaşının Windows'ta ne göreceğini ve Steam ile Epic Games Store için sana neyin kaldığını anlatır.

REngine hiçbir yere bir şey yüklemez. Dışa aktarmak için hesap da internet de gerekmez.

## Başlamadan önce

- Oyununu baştan sona bir kez oyna.
- Oyunu durdur. Açık bir YZ önerisi varsa önce uygula veya ondan vazgeç.
- Kendi projen olmalı. Örnek sahnenin proje klasörü yoktur, bu yüzden dışa aktarılamaz.
- Oyuna yalnızca başlangıç sahnesi girer. Solda sahnenin adına tıklarsan sahnelerin listesi açılır. Başlangıç sahnesinin yanında bir yıldız (★) vardır. Başkasını seçmek için o sahneyi aç ve aynı listede **Başlangıç sahnesi yap** düğmesine bas. Diğer sahneler, gizli nesneler ve başlangıç sahnesinin kullanmadığı dosyalar oyuna girmez.

## Projeyi denetle

1. Yukarıdaki **Dışa aktar** düğmesine bas.
2. Oyunun nereye gideceğini seç: **Arkadaşına gönder**, **Steam** veya **Epic Games Store**.
3. **Oyun menüsünün dili** ve **Oyunun kaydedileceği klasör** için seçimini yap. Başlangıçta İndirilenler klasörün seçilidir.
4. **Kaydet ve denetle** düğmesine bas. Her şey zaten kayıtlıysa denetim, pencere açılınca kendiliğinden başlar.

REngine şimdi eksik dosyaları, bozuk bağlantıları ve özel bilgileri arar. Otomatik bir oyuncu da başlangıç sahnesini bir kez oynar.

![Dışa aktarma penceresi: üç hedef ve denetimlerin sonuçları](../images/tr/export-check.jpg)

### Sorunlar ve uyarılar

| | Sorun | Uyarı |
|---|---|---|
| REngine ne der? | “1 sorun dışa aktarmayı engelliyor.” | “1 uyarı. Oyun yine de dışa aktarılabilir.” |
| Ne demektir? | Oyun çalışmaz veya gizli bir bilgiyi ele verir | Oyun çalışır, ama bir kez daha bak |
| Örnekler | Başlangıç sahnesi boş. Bir modelin dosyası eksik veya REngine dışında değiştirilmiş. Bir dosyada gizli bir anahtara benzeyen yazı var. Steam için bir numara eksik | Diğer sahneler dışarıda kalır. Oyuncu yok. Toplanacak bir şey ve bitiş yok. Otomatik oyuncu bir altına yol bulamadı. Bir fotoğrafta çekildiği yer yazılı. Programın ücretli imzası yok |

Her sonuç ne yapabileceğini söyler. Düzelt ve **Yeniden denetle** düğmesine bas. Uyarılar varken de dışa aktarabilirsin.

Otomatik oyuncu bir insan değildir. Yol bulamadıysa o bölümü kendin oyna. Belki onun görmediği bir yol vardır.

## Oyunu arkadaşına gönder

1. **Arkadaşına gönder** seçeneğini seç ve projeyi denetle.
2. **Dışa aktar** düğmesine bas. REngine dosyaları yazar, hazırlanan oyunu pencere açmadan bir kez kendi kendine oynatır ve her şeyi tek bir ZIP dosyasına koyar. Bu birkaç dakika sürebilir. **Dışa aktarmayı iptal et** geride bir şey bırakmaz.
3. **Oyun hazır** yazısını görünce **Klasörde göster** düğmesine bas.
4. ZIP dosyasını arkadaşına ver, örneğin USB bellekle veya bir bulut klasörüyle. Birçok e-posta hizmeti, içinde program olan ZIP dosyalarını kabul etmez.

![Biten dışa aktarma: oyunun boyutu ve Klasörde göster düğmesi](../images/tr/export-ready.jpg)

REngine hiçbir dosyanın üzerine yazmaz. Aynı ad varsa yeni dosyanın adına bir numara eklenir.

ZIP dosyasında oyun, ihtiyaç duyduğu her şeyin bulunduğu `data` klasörü, ilk adımları anlatan `Beni oku.txt` ve `Licenses.txt` vardır.

## Arkadaşın Windows'ta ne görür?

1. Arkadaşın ZIP dosyasına sağ tıklar ve “Tümünü ayıkla” seçeneğini seçer. Oyun yanındaki dosyalara ihtiyaç duyar, bu yüzden ZIP dosyasının içinden başlatılmamalı.
2. Yeni klasörü ve içindeki klasörü açar, oyunun adını taşıyan programa çift tıklar.
3. Windows onu, bilgisayarı koruduğunu söyleyen bir pencereyle durdurabilir. Önce “Ek bilgi”, sonra “Yine de çalıştır” yazısına tıklayınca oyun açılır.

Bu mesaj, oyunun ücretli bir imzası olmadığı için gelir. Windows oyunu kimin yaptığını bilmez. Mesaj, Windows'un virüs bulduğu anlamına gelmez. Ama her şeyin yolunda olduğu anlamına da gelmez. Arkadaşın yalnızca dosyanın gerçekten senden geldiğini biliyorsa devam etmeli. Oyunu göndermeden önce ona bu mesajdan söz et.

Oyun, DirectX 12 veya Vulkan destekleyen bir ekran kartıyla 64 bit Windows 10 ve 11'de çalışır. Bilgisayara bir şey kurmaz, hesap ve internet istemez. Arkadaşın klasörü silerse oyun da gider.

| Tuş | Ne yapar? |
|---|---|
| W A S D veya ok tuşları | Hareket ettirir |
| Shift | Koşturur |
| Boşluk | Oyuncu bir karakterse zıplatır |
| Sol fare düğmesi | Tıklanan yere götürür |
| Sağ fare düğmesi | Kamerayı döndürür |
| Fare tekerleği | Yaklaştırır veya uzaklaştırır |
| Esc | Menüyü açar |
| F11 | Tam ekran yapar |

## Steam

REngine senin için bir klasör hazırlar, yüklemeyi sen yaparsın. Bunun için Steamworks'te bir geliştirici hesabı gerekir, Steam ayrıca her oyun için ücret alır. Steam ve Epic senden sözleşme ve kişisel bilgiler de ister. Reşit değilsen bunu bir yetişkinle birlikte yap.

1. **Steam** seçeneğini seç. Steamworks sayfalarındaki **App ID** ve **Depot ID** numaralarını ve bir **Sürüm** gir, örneğin 1.0.0. Normalde iki numara birbirinden farklıdır.
2. Projeyi denetle ve **Dışa aktar** düğmesine bas. Oyununun adını taşıyan ve `-Steam` ile biten bir klasör oluşur.

| Klasörde | Ne işe yarar? |
|---|---|
| `content` | Oyuncuların alacağı dosyalar. Bunları değiştirme |
| `scripts` | Yükleme programının okuduğu ayarlar |
| `output` | Yükleme programı raporlarını buraya yazar |
| `OKU - Steam.txt` | Kendi numaraların ve komutlarınla bütün adımlar |

Sana kalanlar:

1. Steamworks SDK'yı indir, koşullarını oku ve kabul edip etmeyeceğine karar ver. Yükleme programı onun içindedir.
2. Yüklemeler için ayrı bir Steam hesabı aç. Bu hesabın yalnızca iki yetkisi olsun: “Edit App Metadata” ve “Publish App Changes To Steam”.
3. Steamworks'te oyunu hangi programın başlattığını yaz, depoyu paketlere ekle ve bu ayarları yayımla.
4. Yönergedeki ilk komutu çalıştır. O yalnızca deneme yapar, bir şey yüklemez. Sonra ikincisini çalıştır.
5. Yüklenen oyunu bir beta dalına al, Steam'den kur ve dene. Ancak ondan sonra “default” dalına al.
6. Mağaza sayfasını doldur. “Content Survey” bölümünde nelerin YZ ile yapıldığını yaz. Steam sayfayı ve oyunu yayından önce inceler.

## Epic Games Store

REngine burada da bir klasör hazırlar, yüklemeyi yine sen yaparsın. Bunun için Epic Developer Portal'da bir hesap gerekir.

1. **Epic Games Store** seçeneğini seç ve bir **Sürüm** gir. **Organization ID**, **Product ID**, **Artifact ID** ve **Client ID** kutuları şimdilik boş kalabilir.
2. Projeyi denetle ve **Dışa aktar** düğmesine bas. Oyununun adını taşıyan ve `-Epic` ile biten bir klasör oluşur.

| Klasörde | Ne işe yarar? |
|---|---|
| `build` | Oyuncuların alacağı dosyalar. Bunları değiştirme |
| `cloud` | Yükleme programı kendi dosyalarını burada tutar |
| `OKU - Epic.txt` | Yükleme komutuyla birlikte bütün adımlar |

Sana kalanlar:

1. Epic'ten BuildPatch Tool'u indir.
2. Dört numarayı portalda bul. Hangisinin nerede yazdığı yönergede var.
3. Portal sana bir de “client secret” verir. Bu bir paroladır. Onu yalnızca yönergedeki gibi komut penceresine yaz. REngine bunu hiçbir zaman sormaz. Kimseye verme.
4. Yönergedeki komutu çalıştır. Her sürüm yalnızca bir kez yüklenebilir, bu yüzden bir sonrakini daha büyük bir numarayla dışa aktar.
5. Portalda “Manage Platforms” seçeneğini seç ve Windows'u işaretle. Oyunu kur, dene ve incelemeye gönder.

## Sonuçlara bir YZ baksın

Buna mecbur değilsin. Bir [YZ hesabı](ai.tr.md) bağladıysan denetimlerden sonra **YZ incelemesi (isteğe bağlı)** bölümünü aç. **YZ’ye gidecek metni göster…** sana metnin tamamını gösterir. **Bir kez gönder** YZ hesabına yalnızca bu metni ve REngine'in değişmez kurallarını gönderir. **Vazgeç** hiçbir şey göndermez. Metinde dosya, anahtar veya klasör yoktur. Gelen yanıt projende bir şeyi değiştirmez.

## Henüz neler denenmedi?

REngine'in yapıldığı bilgisayarda otomatik bir oyuncu, dışa aktarılmış bir oyunu ZIP'ten çıkarılmış hâliyle başlattı ve kazandı. Bir deneme aracı da gerçek pencerede tuşlar ve tıklamalarla oynadı: kazanma, yeniden oynama, duraklatma menüsü, tam ekran ve çıkış. Şunları henüz kimse denemedi: dışa aktarılmış bir oyunu sonuna kadar oynayan bir insan, Windows'u yeni kurulmuş ikinci bir bilgisayar, internetten gelen bir dosyada Windows'un mesajı ve Steam'e veya Epic'e gerçek bir yükleme.
