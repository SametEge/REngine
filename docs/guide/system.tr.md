# Sistem gereksinimleri ve bilinen sınırlar

[English](system.md)

Bu sayfada nasıl bir bilgisayar gerektiği, nelerin gerçekten denendiği ve nelerin henüz çalışmadığı yazıyor.

Burada “denendi” sözü, gerçek bir bilgisayarda çalıştığı anlamına gelir. Bir şeyi yalnızca bir test programı denediyse veya hiç kimse denemediyse bu da açıkça yazar.

## Bilgisayarında ne olmalı?

| | Gereken | Gerçekten denenen |
| --- | --- | --- |
| Windows | 64 bit Windows 11 ya da Windows 10 sürüm 1809 veya daha yenisi | Windows 11 Pro, derleme 26300 |
| İşlemci | Intel veya AMD'nin 64 bit bir işlemcisi | AMD Ryzen 5 7500X3D |
| Ekran kartı | DirectX 12 veya Vulkan destekleyen bir kart. İşlemcinin içindeki grafik birimi de olur. | GeForce RTX 5070 ve işlemcinin içindeki Radeon |
| Bellek (RAM) | En az ne kadar gerektiğini kimse ölçmedi | 16 GB |
| Boş yer | Yaklaşık 90 MB, bir de oyunların için yer | Çok daha fazla boş yeri olan sıradan bir disk |
| Ekran | Pencere en az 900 × 540 piksel ister, Windows ölçeği %100 iken | Genişliği 900 pikselden başlayan pencereler. En küçük yüksekliğe yalnızca resimlerde bakıldı |
| İnternet | Oyun yapmak, oynamak ve dışa aktarmak için gerekmez. Yapay zekâ (YZ) hesapları, 3B model yapan Meshy hizmeti ve başka bir ağdaki arkadaşların için gerekir. | Hesap olmadan oyun yapmak ve dışa aktarmak |

Başka bir şey kurman gerekmez. Yalnızca iki ek özellik kendi programını ister: Blender araçları için Blender 4.2 veya daha yenisi, **ChatGPT ile giriş yap** için de Codex programı gerekir.

**Bilgisayarımda hangi Windows var?** **Win+R** tuşlarına bas, `winver` yaz ve **Enter** tuşuna bas.

Kurulum programı işini bitirmeden önce Windows sürümüne, boş yere ve ekran kartına bakar. Eksik bir şey varsa söyler.

**Hiçbir ekran kartı çalışmazsa ne olur?** REngine sırayla Vulkan, Direct3D 12 ve OpenGL'i dener. Direct3D 12, DirectX 12'nin bir parçasıdır. Hiçbiri çalışmazsa görüntüyü işlemci çizer. Bu yavaştır ama projeni yine de açıp kaydedebilirsin. Dışa aktardığın oyun da aynısını yapar, daha az ayrıntıyla ve gölgesiz çizer.

## Ne kadar yer kaplar?

| Dosya | Boyut |
| --- | --- |
| `REngine-Setup.exe` | yaklaşık 26 MB |
| `REngine-Portable.zip` | yaklaşık 22 MB |
| Kurulduktan sonra REngine | yaklaşık 81 MB |
| Dışa aktardığın her oyunun içindeki program | ZIP içinde yaklaşık 5 MB. Modellerin, resimlerin ve seslerin buna eklenir. |

## Ne kadar hızlı?

FPS, bir saniyede çizilen görüntü sayısıdır. Ne kadar yüksekse hareketler o kadar akıcı olur.

Aşağıdaki sayılar, yukarıdaki Ryzen işlemcinin içindeki grafik birimiyle ölçüldü. Denenen iki grafik biriminden yavaş olanı budur.

| Ne çizildi? | Görüntünün boyutu | Direct3D 12 | Vulkan |
| --- | --- | --- | --- |
| Pine Ridge şablonu, 83 nesne | 1600 × 900 | 302 FPS | 203 FPS |
| Hareket eden 2.988 nesne, **Düşük** kalite | 1920 × 1080 | 178 FPS | 124 FPS |
| Hareket eden 2.988 nesne, **Orta** kalite | 1920 × 1080 | 133 FPS | 95 FPS |
| Hareket eden 2.988 nesne, **Yüksek** kalite | 1920 × 1080 | 108 FPS | 81 FPS |
| Hareket eden 2.988 nesne, **En yüksek** kalite | 1920 × 1080 | 57 FPS | 53 FPS |

GeForce RTX 5070, 21.248 nesneli çok büyük bir sahneyi 3840 × 2160 boyutunda çizdi. Vulkan ile hiçbir şey hareket etmezken 215, her şey hareket ederken 166 FPS'e ulaştı. O sırada kartı başka programlar da kullanıyordu, yani boş bir kart daha fazlasını yapabilir.

REngine 2.988 nesne için kaliteye göre 50 ile 241 MB arasında ekran kartı belleği kullandı.

Bu görüntüleri bir test programı pencere açmadan çizdi. Bütün panelleriyle editörün hızı ölçülmedi. Kendi bilgisayarındaki sayılar **Ayarlar** › **Grafik** sayfasında yazar. Ayarları sağ üstteki dişliyle açarsın. Sayıları çalışırken de görmek için **Ölçümleri 3B görünümde göster** seçeneğini aç.

![Ayarlar içindeki Grafik sayfası: kullanılan ekran kartı, kalite ve ölçülen sayılar](../images/tr/graphics.jpg)

## Bilinen sınırlar

Listenin tamamı bu. En önemlisi ilk tablodur. Becerilerin ve odaların kesin sınırları kendi rehberlerinde yazar.

### Eksik olanlar ve henüz denenmeyenler

| Sınır | Senin için anlamı | Ne yapabilirsin? |
| --- | --- | --- |
| REngine'in dijital imzası yok. | Windows onu kimin yaptığını bilmez ve bir uyarı gösterir. Akıllı Uygulama Denetimi açıksa program hiç açılmayabilir. | [Dosyayı denetle](../../README.tr.md#dosyayı-denetle). Sonra **Ek bilgi**'yi ve **Yine de çalıştır**'ı seç. REngine için hiçbir korumayı kapatma. |
| Kimse yeni kurulmuş bir Windows'ta denemedi. | Kurulum ve dışa aktarılan oyunlar yalnızca REngine'in yapıldığı bilgisayarda çalıştı. Seninkinde bir şey eksik olabilir. | Açılmazsa [bize yaz](https://github.com/SametEge/REngine/issues/new/choose). |
| Kimse iki gerçek bilgisayar arasında oda denemedi. | Şimdiye kadar tek bir bilgisayardaki iki pencerede iki editör birlikte çalıştı. | Çalıştığını görene kadar proje klasörünün bir kopyasını sakla. |
| Kimse ayrı bir AMD kartını veya Intel'in grafik birimlerini denemedi. | DirectX 12 veya Vulkan ile çalışmaları gerekir ama bunun kanıtı yok. | Görüntü bozuksa **Ayarlar** › **Grafik** sayfasında başka bir **Grafik arabirimi** seç. |
| Kimse ARM işlemcili bir bilgisayarda denemedi. | Windows 11 orada Intel ve AMD programlarını çalıştırabilir. REngine'in çalışıp çalışmadığı bilinmiyor. | Intel veya AMD işlemcili bir bilgisayar kullan. |
| macOS ve Linux sürümü yok. | GitHub kodu denetlemek için orada derliyor ama REngine'i orada kimse açmadı. | Windows yüklü bir bilgisayar kullan. |
| Kimse bu sürümü gerçek bir YZ hesabıyla denemedi. | Testlerde YZ hizmetleri ve Meshy yerine taklitleri kullanılır. | Her onay isteğini kabul etmeden önce oku. |

### Windows ve kurulum

| Sınır | Senin için anlamı | Ne yapabilirsin? |
| --- | --- | --- |
| REngine kendini güncellemez. | Yeni bir sürüm çıktığını söylemez. | [İndirme sayfasına](https://github.com/SametEge/REngine/releases) bak ve yeni kurulumu çalıştır. Projelerin ve ayarların kalır. |
| Kurulum tek bir Windows hesabı içindir. | Aynı bilgisayardaki diğer hesaplar REngine'i görmez. | Kurulumu her hesapta ayrı çalıştır. |
| Taşınabilir kopya, kurulu olanla aynı ayarları kullanır. | İkisi de aynı projeleri ve hesapları gösterir. | Bir şey yapman gerekmez. Ayarlar `%LOCALAPPDATA%\REngine` klasöründedir. |
| İlk açılış daha uzun sürebilir. | Bir denemede yaklaşık 10 saniye sürdü. Sonrakiler bir saniyeden kısaydı. | Biraz bekle. |
| Ekran okuyucular REngine'i ve kurulum penceresini okuyamaz. | Ekranı göremeyen biri editörü kullanamaz. | Yalnızca kurulum pencere olmadan da çalışır: `REngine-Setup.exe --quiet` |

### Dosyalar ve projeler

| Sınır | Senin için anlamı | Ne yapabilirsin? |
| --- | --- | --- |
| Modeller GLB ya da her şeyi içinde olan glTF olmalıdır. | FBX, OBJ ve Blender dosyaları açılmaz. | Modeli Blender'da aç ve glTF Binary (`.glb`) olarak dışa aktar. |
| Resimler PNG veya JPEG olmalı, eni ve boyu 4096 pikseli geçmemelidir. | Daha büyük resimler kabul edilmez. | Resmi önce küçült. |
| Sesler 16 bit WAV olmalı ve 16 MB'ı geçmemelidir. | MP3 ve OGG açılmaz. | Sesi bir ses programıyla WAV olarak kaydet. |
| Bir dosya en çok 64 MB olabilir. Bir projeye toplam 256 MB'lık en çok 32 dosya ve 32 sahne sığar, `scene.json` dosyası da 16 MB'ı geçemez. | Fazlası eklenmez. | Yalnızca oyunun ihtiyaç duyduğu dosyaları ekle. |
| **Geri al** son 128 adımı hatırlar. | Daha eski adımlar geri alınamaz. Başka bir proje açınca veya bir odaya girince adımlar silinir. | Büyük bir değişiklikten önce proje klasörünü kopyala. |
| Projeden kaldırdığın dosya `assets` klasöründe kalır. | Proje klasörü küçülmez. | Bir şey yapman gerekmez. Biten oyuna yalnızca kullandığı dosyalar girer. |
| Bir proje açılırken veya kaydedilirken pencere bekler. | 86 MB'lık bir projeyi açmak 0,2 saniye sürdü. | Biraz bekle. |
| Ç, İ, Ö, Ş veya Ü ile başlayan adlar Z'den sonra gelir. | Liste sırasız görünür. | Listenin üstündeki aramayı kullan. |
| Klasör, nesne adının bir parçasıdır. | Bir nesneyi yeniden adlandırırken `Ağaçlar / Çam 3` gibi bir yazı görürsün. | Yalnızca eğik çizgiden sonrasını değiştir. |

### Oyun yapmak

| Sınır | Senin için anlamı | Ne yapabilirsin? |
| --- | --- | --- |
| Nesneler düşmez, yuvarlanmaz ve birbirini itmez. | Üst üste koyduğun kutular öylece durur. Duvarlar ve diğer engeller oyuncuyu yine de durdurur. | Oyununu yürümek, zıplamak, toplamak ve bitişe varmak üzerine kur. |
| Animasyon yapmak için bir pencere yok. | Yalnızca hareketlerini kendisi getiren bir karakter yürüyebilir. | Hareketleri Blender'da yap ya da karakteri Meshy'ye yaptır. |
| Kendi kuralını yazamaz ve kendi tuşlarını seçemezsin. | Toplama ve bitiş için hazır kurallar var. Oyuncu WASD veya ZQSD ile ve ok tuşlarıyla yürür. | Hazır kuralları kullan. |
| Bir sahnede tek bir güneş vardır, lamba yoktur. | Bir evin içini aydınlatamazsın. | Güneşi alçalt ve parlak renkler kullan. |
| Kopyaladığın sahne kendi başınadır. | Birinde sonradan yaptığın değişiklik diğerine geçmez. | Sahneyi önce bitir, sonra kopyala. |
| Tıklama, modelin çevresindeki kutuya göre çalışır. | Görünen şeklin biraz dışına tıklasan da model seçilebilir. | Sahne listesinden adına tıkla. |

### Biten oyunlar

| Sınır | Senin için anlamı | Ne yapabilirsin? |
| --- | --- | --- |
| Biten oyunda tek bir sahne olur. | Art arda gelen bölümler yapamazsın. | Sahneyi **Başlangıç sahnesi yap** ile seç. |
| Biten oyunlar yalnızca 64 bit Windows 10 ve 11'de çalışır. | Mac'i veya telefonu olan arkadaşın oynayamaz. | Oyunu ona kendi bilgisayarında göster. |
| Biten oyunların da imzası yoktur. | Arkadaşın, senin gördüğün uyarının aynısını görür. | Oyunu göndermeden önce ona [ne yapacağını](export.tr.md#arkadaşın-windowsta-ne-görür) anlat. |
| Virüs tarayıcısı yeni bir oyunu durdurabilir. | Dışa aktarma yarıda kalır ya da arkadaşın oyunu açamaz. | Nedeni bu olabilirse REngine söyler. O zaman yeniden dene. |
| Oyunun simgesi REngine'in simgesidir. | Oyunun kendi resmi olmaz. | Şimdilik bir yolu yok. |
| Oyunun menüsünde ses yalnızca açılıp kapanır. | Ses düzeyi ve kalite ayarı yoktur, ekran kartı da seçilemez. | Windows'un ses ayarını kullan. |
| Otomatik deneme bir insan değildir. | Oyunun kazanılabildiğini görür. Eğlenceli olup olmadığını göremez. | Oyunu baştan sona bir kez kendin oyna. |
| Gizli bilgi araması yalnızca bilinen biçimleri tanır. | Yaygın anahtarları, klasör adlarını ve fotoğraftaki konumu bulur. Resimlerin içindeki yazıyı okumaz. | Oyunu paylaşmadan önce dosyalarına kendin bak. |
| REngine ile yapılan bir oyunu henüz kimse Steam'e veya Epic'e yüklemedi. | REngine klasörü ve yönergeleri hazırlar. Mağazaların sayfaları farklı görünebilir. | Önce yalnızca senin görebildiğin bir sürümle dene. |

### YZ ve beceriler

| Sınır | Senin için anlamı | Ne yapabilirsin? |
| --- | --- | --- |
| Hesabın yoksa sohbet yalnızca birkaç komut bilir. | Eklediğin bir modeli yerleştirebilir veya küçültebilir, bir resmi de bir nesnenin üstüne kaplayabilir. | Gerisini elle yap ya da [bir hesap bağla](ai.tr.md). |
| YZ hata yapar. | Bir öneri, kulağa ne kadar emin gelirse gelsin yanlış olabilir. | **Uygula** düğmesine basmadan önce önizlemeye bak. **Geri al** onu geri alır. |
| 4.096'dan fazla nesnesi olan bir sahnede öneriler uygulanmaz. | YZ ve YZ programları orada hiçbir şeyi değiştiremez. | Bu sahneyi elle değiştir ya da daha küçük birkaç sahne kur. |
| **ChatGPT ile giriş yap** kullanılırken REngine, Codex programının araçlarını adlarına göre kapatmak zorundadır. | Yeni bir Codex'te REngine'in bilmediği bir araç olabilir. REngine o zaman yanıtı durdurur ama araç çoktan başlamış olabilir. | Bu riski istemiyorsan başka bir hesap bağla. |
| Beceri yalnızca yazıdan oluşur, sohbet de aynı anda tek beceri kullanır. | Becerinin içindeki programlar çalışmaz, uzun becerilerin tamamı gönderilmez. | Bütün sınırlar [beceri rehberinde](skills.tr.md#nelere-izin-yok) yazar. |
| Becerinin yazarı ve sürümü, becerinin kendi içinde yazar. | Bunu kimse doğrulamadı. | Yalnızca güvendiğin kişilerin becerilerini kur. |
| Beceriler senin bilgisayarında kalır. | Proje klasöründe ve odada bulunmazlar. | Diğer bilgisayarda beceriyi yeniden kur. |

### YZ programları

Claude Code, Codex, Cursor ve Antigravity açık projende çalışabilir. Nasıl olduğunu [YZ sayfası](ai.tr.md) anlatır.

| Sınır | Senin için anlamı | Ne yapabilirsin? |
| --- | --- | --- |
| Cursor'ın ve Antigravity'nin bağlantıyı kullandığını kimse görmedi. | REngine kaydı yazar, kayıt doğrudan başlatılınca çalışır. Programın onu gerçekten yükleyip yüklemediğini henüz kimse bilmiyor. | Programın ayarlarındaki listede REngine var mı diye bak. |
| Kimse dört programın hiçbiriyle gerçek bir sohbet yapmadı. | Claude Code ve Codex, hesap olmadan yapılan bir denemede bağlandı. | Projenin bir kopyasında küçük bir istekle başla. |
| Bir program yalnızca kendi son değişikliğini geri alabilir. | Sonrasında sahneyi biri değiştirdiyse bunu da yapamaz. Odada ise hiç geri alamaz. | **Geri al** düğmesini kendin kullan. |
| Odada bir değişiklik, sen onu kabul ettikten sonra da geri çevrilebilir. | Program, değişikliğinin yerinde olduğunu sanır. Sen ise bir kart görürsün. | Neye karar verdiğini programa söyle. |
| REngine, içinde yorum olan bir JSON ayar dosyasını değiştirmez. | Bağlantı yazılmaz, dosyan olduğu gibi kalır. | **Kaydı kopyala** düğmesine bas ve kaydı elle ekle. |
| Programlar, yönetici olarak açılmış bir REngine'e ulaşamaz. | Bağlantı kurulmaz. | REngine'i normal biçimde aç. |
| Pencere simge durumundayken oyun duraklar. | Oyunu deneyen bir program bekler. | Pencereyi açık bırak. |

### Birlikte çalışmak

| Sınır | Senin için anlamı | Ne yapabilirsin? |
| --- | --- | --- |
| Arada bir sunucu yok. | Başka bir ağdaki arkadaşların kendiliğinden bağlanamaz. | Özel bir ağ (VPN) ya da port yönlendirme kullan. İkisini de [oda rehberi](room.tr.md#başka-ağdaki-arkadaşlar) anlatır. |
| Oda, sahibinin editörüyle birlikte kapanır. | Diğerleri kendi kopyalarında devam eder. Oda yeniden açılınca kendiliğinden dönerler. | Editörü açık bırak. Komut satırını biliyorsan: Program klasöründeki `rengine_server.exe`, odayı editör olmadan açık tutar. |
| Odada aynı anda 16 kişi olabilir, çok büyük projeler de sığmaz. | Daha fazlası giremez, daha büyük şeyler diğerlerine ulaşmaz. | Bütün sayılar [bu tabloda](room.tr.md#sınırlar) yazar. |
| Bazı şeyler diğerlerine sonradan ulaşır. | YZ'den gelen yeni bir model, sen kabul edene kadar onlara kutu gibi görünür. Yeni bir kamp ateşi de ancak odaya yeniden girdiklerinde titrer. | Bir şey yapman gerekmez. |
| Davetin süresi, odanın bulunduğu bilgisayarın saatine göre biter. | O saat yanlışsa davet erken veya geç biter. | Saati Windows'un kendisi ayarlasın. |
| İki kişi aynı şeyi değiştirirse birinin karar vermesi gerekir. | Soru, odadan çıkınca kapanır. O zaman diğer kişinin sürümü kalır. | Çıkmadan önce **Benimkini kullan** veya **Onunki kalsın** ile karar ver. |
| 24 yanlış denemeden sonra o adres 60 saniye bekler. | Aynı modemin arkasındaki herkes bu sınırı paylaşır. | Bir dakika bekle ve en yeni bağlantıyı kullan. |
| Editörün kapanması 2–3 saniye sürebilir. | Karşı taraf yanıt vermediğinde olur. | Biraz bekle. |
| Kimse bir elektrik kesintisini denemedi. | Yalnızca zorla kapatılan bir program denendi. Yapılan iş yerindeydi. | Projeni arada bir kaydet. |

### Görüntü

| Sınır | Senin için anlamı | Ne yapabilirsin? |
| --- | --- | --- |
| DLSS, FSR 2 ve sonrası ile ışın izleme yok. | REngine ışığı ve gölgeleri daha basit bir yolla çizer. | Yavaşsa **Ayarlar** › **Grafik** sayfasında daha düşük bir **Çözünürlük** seç. |
| AMD ve Intel kartlarının toplam belleği görünmez. | Yalnızca REngine'in ne kadar kullandığını görürsün. | Toplamı Windows'un Görev Yöneticisi gösterir. |
| Donan bir sürücü bellekte kalır. | REngine onsuz devam eder. | REngine'i kapatıp yeniden aç. |

## Lisanslar

REngine ücretsizdir. Onu [MIT Lisansı](../../LICENSE-MIT) veya [Apache Lisansı 2.0](../../LICENSE-APACHE) ile kullanabilirsin, hangisini istersen.

İçinde başka birçok insanın emeği var: 400'e yakın paket. Adları ve lisans metinleri, programın yanındaki `licenses` klasöründedir. Dışa aktardığın her oyun kendi listesini alır.
