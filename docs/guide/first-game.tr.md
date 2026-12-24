# İlk oyunun

[English](first-game.md)

Küçük, üç boyutlu (3B) bir oyun yapacaksın. Mavi bir top dört altını toplayacak ve yeşil kapıdan geçecek. Kod yazmana da hesap açmana da gerek yok. Sonunda arkadaşına gönderebileceğin bir dosyan olacak.

Kalın yazılanlar, REngine'de ekranda gördüğün adlardır. Tırnak içindekiler, REngine'in ya da Windows'un sana söyledikleridir.

## Neye ihtiyacın var?

- 64 bit Windows 10 (1809 veya daha yeni bir sürüm) ya da Windows 11 yüklü bir bilgisayar.
- DirectX 12 veya Vulkan destekleyen bir ekran kartı. Bunu araştırman gerekmez. Kartın yetmezse kurulum programı söyler.
- Tekerlekli bir fare.

## 1. REngine'i aç

1. [REngine-Setup.exe](https://github.com/SametEge/REngine/releases/latest/download/REngine-Setup.exe) dosyasını indir ve aç.
2. Tarayıcın seni uyarırsa dosyayı yine de indir. Windows bilgisayarını koruduğunu söyleyen bir pencere gösterebilir, çünkü REngine'in henüz ücretli bir imzası yok. Önce “Ek bilgi”, sonra “Yine de çalıştır” yazısına tıkla.
3. **Kur** düğmesine bas ve “REngine hazır” yazısını bekle. Sonra **REngine'i aç** düğmesine bas.

Bunun yerine ZIP dosyasını mı aldın? Tamamını ayıkla ve `rengine_editor.exe` dosyasını aç.

![REngine'in kurulum penceresi ve kurma düğmesi](../images/tr/setup.jpg)

Başlangıç sayfası gelir: “REngine'e hoş geldiniz”. Yazılar başka bir dildeyse sol altta **Türkçe** düğmesine bas.

## 2. Projeyi oluştur

Proje, bilgisayarında oyununa ait her şeyin durduğu klasördür.

1. **Parkurla başla** düğmesine bas. Bu düğmeyi REngine'i ilk açtığında görürsün. Başka bir gün onun yerine soldaki **Yeni proje** düğmesine bas.
2. **Topla ve bitir** seçeneğine bas. Bu, hazır gelen küçük bir oyundur. Onu sen değiştireceksin.
3. **Proje adı** altındaki kutuya tıkla, oradaki adı sil ve oyununa bir ad yaz, örneğin “Altın Yolu”. Bu adı arkadaşın da görecek.
4. **Başlangıç altını** 3 olarak kalsın.
5. **Proje oluştur** düğmesine bas.

![Yeni proje sayfası: altınlı şablon seçili, ad Altın Yolu, altın sayısı üç](../images/tr/first-game-1.jpg)

Karşına küçük bir ada çıkar. Üzerinde bir yol, üç sarı altın ve yeşil bir kapı vardır. Öndeki mavi top oyuncudur.

## 3. Etrafına bak

![Editör: solda sahnenin listesi, ortada ada, sağda özellikler](../images/tr/first-game-2.jpg)

- Solda **Sahne** var. Oyunundaki her şeyin listesidir.
- Ortada sahnenin kendisi var.
- Sağda **Özellikler** var. Son tıkladığın şeyle ilgili her şeyi gösterir.

Fareyi ekranın ortasına getir ve şunları dene:

| Ne yaparsın? | Ne olur? |
| --- | --- |
| Sağ fare tuşunu basılı tutup fareyi oynat | Görüntü döner |
| Tekerleği çevir | Görüntü yaklaşır veya uzaklaşır |
| Tekerleği basılı tutup fareyi oynat | Görüntü kayar |

Kayboldun mu? Sahnenin üstündeki kıvrık oka tıkla. Adı **Kamerayı sıfırla**. Topu, altınları ve kapıyı yeniden görürsün.

Ekranda bir de yapay zekâ (YZ) sohbeti var. Bu oyun için ona ihtiyacın yok.

## 4. Bir altını taşı

Üç altın düz bir çizgide duruyor. Bu fazla kolay.

1. Ortadaki altının üzerinde sol fare tuşuna bas ve basılı tut.
2. Fareyi yana doğru çek. Altın da gelir. Altın hâlâ adanın üstündeyken bırak, çünkü top adadan çıkamaz.
3. Sağ tarafa bak. “Altın 02” bu altının adıdır. **Konum** yanındaki sayılar onun nerede durduğunu söyler.
4. Yukarıdaki **Geri al** düğmesine bas. Altın eski yerine döner. Her adımı böyle geri alabilirsin.
5. Şimdi altını yeniden yana taşı.

## 5. Dördüncü altını ekle

1. Solda **+ Toplanabilir ekle** düğmesine bas. “Altın 04”, boşalan yere gelir.
2. Sağda “Kural eklenene kadar puan vermez.” yazar. **Kural ekle** düğmesine bas.

Kuralın ne dediğini hemen üstünde okuyabilirsin. Üç parçası vardır. Birçok oyunda kurallar böyle çalışır:

- Olay: oyuncu altına değer.
- Koşul: altın henüz toplanmamıştır.
- Eylem: altın kaybolur ve skor artar.

## 6. Oyna ve kazan

1. Yukarıdaki **Oynat** düğmesine bas. “Skor 0 / 4” yazısını görürsün.
2. Topu W, A, S ve D tuşlarıyla ya da ok tuşlarıyla yürüt. Koşmak için Shift'i basılı tut. Zeminde bir yere tıklarsan top oraya gider.
3. Dört altını da topla ve yeşil kapıdan geç. Kapı, altınların hepsini toplamanı bekler.

![Oyun oynanırken: top yolda, skor sahnenin üstünde](../images/tr/first-game-3.jpg)

“Kazandın!” yazısını ve skorunu görürsün: dörtte dört.

![Oyunun sonu: Kazandın yazısı ve 4 / 4 skor](../images/tr/first-game-4.jpg)

**Durdur** düğmesine ya da Esc tuşuna bas. Top da altınlar da yerlerine döner. Oynamak projeni değiştirmez.

## 7. Kaydet

Yukarıdaki **Kaydet** düğmesine bas. “Proje kaydedildi.” yazısını görürsün.

Bu düğmedeki yazının yanında yıldız varsa kaydedilmemiş bir değişiklik vardır. Ctrl ve S tuşlarıyla da kaydedebilirsin.

## 8. Kendi modelini ekle

Model, başka bir programda, örneğin Blender'da yapılmış bir 3B nesnedir. REngine `.glb` dosyalarını ve her şeyi tek dosyada taşıyan `.gltf` dosyalarını açar.

Modelin yok mu? Bizim mavi kristali al: [Kristal.gltf](../../crates/rengine_runtime/tests/fixtures/Kristal.gltf) sayfasını aç ve sağ üstteki “Download raw file” düğmesine bas.

1. Dosyanın bulunduğu klasörü aç. Klasörün penceresini REngine'in yanına koy ki ikisini de görebilesin.
2. Dosyayı adanın üstüne, yolun kenarına sürükle. “Buraya yerleştir” yazısını görünce bırak.

“Kristal.gltf sahneye yerleştirildi.” yazısını görürsün. Kristal artık adada duruyor.

![Yolun yanında bir kristal ve projenin listesinde dosyası](../images/tr/import.jpg)

Dosya artık soldaki **Proje dosyaları** listesinde de var. Oradan sahneye yeniden sürükleyebilirsin. **İçe aktar** düğmesi, sürüklemeden bu listeye dosya ekler.

## 9. Oyunu arkadaşına gönder

1. Yukarıdaki **Dışa aktar** düğmesine bas. Bir pencere açılır. **Arkadaşına gönder** zaten seçilidir.
2. **Kaydet ve denetle** düğmesine bas. REngine projeyi kaydeder, hata arar ve oyunu bir kez kendi kendine oynar. Her şey zaten kayıtlıysa bunu kendiliğinden yapar.

![Denetimden sonra dışa aktarma penceresi, bir uyarıyla](../images/tr/export-check.jpg)

“1 uyarı. Oyun yine de dışa aktarılabilir.” yazar. Uyarı, senin oyununun da ücretli bir imzası olmadığını söyler. Windows, 1. adımda sana sorduğunu arkadaşına da soracak.

3. **Oyunun kaydedileceği klasör**, dosyanın nereye gideceğini gösterir. Değiştirmezsen bu, indirilenler klasörüdür.
4. **Dışa aktar** düğmesine bas. REngine oyunu paketler, bir kez penceresiz başlatır ve dener. Bu birkaç dakika sürebilir.
5. **Oyun hazır** yazısını bekle ve **Klasörde göster** düğmesine bas.

![Dışa aktarmanın son sayfası, biten dosyanın yeriyle](../images/tr/export-ready.jpg)

ZIP dosyası oyununun adını taşır. Onu arkadaşına gönder. Sonraki üç adımı [Arkadaşın Windows'ta ne görür?](export.tr.md#arkadaşın-windowsta-ne-görür) bölümü gösterir: dosyayı ayıklamak, programı açmak ve Windows'un sorusunu yanıtlamak.

Arkadaşına da seninki gibi bir bilgisayar gerekir. REngine, hesap ya da internet gerekmez. Biten oyunları şimdiye kadar yalnızca yapıldıkları bilgisayarda denedik. Oyunun başka bir bilgisayarda açılmazsa [bize yaz](https://github.com/SametEge/REngine/issues/new/choose).

## Bir şey yolunda gitmezse

| Ne görüyorsun? | Ne işe yarar? |
| --- | --- |
| Sonda skor 4 değil 3 | Yeni altının kuralı yok. Oyunu durdur, altına tıkla ve **Kural ekle** düğmesine bas. |
| Kapı hiçbir şey yapmıyor | Bir altın eksik. Skora bak. |
| Top bir altına ulaşamıyor | Altın adanın dışında. Oyunu durdur ve altını taşı. |
| Yanlış bir şey yaptın | Gerektiği kadar **Geri al** düğmesine bas. |
| REngine dosyanı almıyor | `.glb` ve `.gltf` modelleri, `.png` ve `.jpg` resimleri ve `.wav` sesleri alır. Ne kadar büyük olabileceklerini [bu tablo](system.tr.md#dosyalar-ve-projeler) gösterir. |
| Dışa aktarma bir sorunla duruyor | Kırmızı işaretli satırı oku. Neyin yanlış olduğunu söyler. Düzelt ve yeniden denetle. |

## Sırada ne var?

Başka bir gün devam etmek için REngine'i aç ve oyununu **Projelerim** içinden seç.

- [Yapay zekâdan yardım al](ai.tr.md)
- [Yapay zekâya yeni bir iş öğret](skills.tr.md)
- [Arkadaşlarınla birlikte yap](room.tr.md)
- [Biten oyunlar hakkında her şey, Steam ve Epic için de](export.tr.md)
- [Grafik, bilgisayarlar ve bilinen sınırlar](system.tr.md)
