# Bir odada birlikte çalışın

[English](room.md)

Odada birkaç kişi aynı projede aynı anda çalışır, herkes diğerlerinin değiştirdiklerini görür. Oda tek bir bilgisayarda çalışır, diğerleri bir bağlantıyla içeri girer. Kimsenin hesap açması gerekmez.

## Neye ihtiyacınız var?

- Herkeste REngine'in aynı sürümü olmalı.
- Oda, onu açan kişinin bilgisayarında çalışır. REngine orada açık kalmalı.
- Bilgisayarlar aynı ağda olmalı, örneğin aynı evde. Başka yerdeki arkadaşların için [Başka ağdaki arkadaşlar](#başka-ağdaki-arkadaşlar) bölümünü oku.

İki gerçek bilgisayarla henüz kimse oda denemedi, ne aynı evde ne de internet üzerinden. Şimdiye kadar tek bilgisayardaki iki editör birlikte çalıştı: otomatik testlerde ve iki gerçek pencerede. Bağlantının kopması da böyle denendi. Odayı önce projenin bir kopyasıyla dene.

## Oda aç

1. Projeni aç ve yukarıdaki **Oda** düğmesine bas.
2. **Diğerlerinin göreceği adınız** kutusuna adını yaz, örneğin Deniz.
3. **Odaya kim ulaşabilsin?** altında **Ağımdaki bilgisayarlar** seçeneğini seç. Önce yalnızca pencereye göz atmak istiyorsan **Yalnızca bu bilgisayar** seçeneğini seç. O zaman başka kimse giremez.
4. **Odayı aç** düğmesine bas.

Windows bir kez, diğerlerinin REngine'e ulaşıp ulaşamayacağını sorabilir. Özel ağlar için izin ver. REngine güvenlik duvarını hiçbir zaman kendisi değiştirmez.

Oda TCP 47800 portunu kullanır. Port, gelen bağlantının hangi program için olduğunu bilgisayarına söyleyen bir numaradır. Bu numarayı başka bir program kullanıyorsa REngine 47807'ye kadar sıradaki boş numarayı alır.

## Birini davet et

1. **Birlikte çalışın** penceresinde **Davet et** bölümünü aç.
2. **Yeni gelen ne yapabilsin?** altında **Düzenleyebilir** veya **Yalnızca izleyebilir** seçeneğini seç.
3. **Bağlantının süresi** için **1 saat**, **1 gün**, **1 hafta** veya **30 gün** seç. Yanında kaç kişinin girebileceğini seç, 1 ile 16 arasında.
4. **Bağlantı oluştur ve kopyala** düğmesine bas. Bağlantı artık panoda. Arkadaşına yazdığın mesaja Ctrl+V ile yapıştır.

![Davet et bölümü: yetki, bağlantının süresi ve Bağlantı oluştur ve kopyala düğmesi](../images/tr/room-invite.jpg)

Davet bağlantısı parola gibidir: Elinde olan içeri girer. Yalnızca davet ettiğin kişilere gönder. REngine onu ekranda hiç göstermez, böylece kimse omzunun üstünden okuyamaz. **Hâlâ geçerli bağlantılar** altında bir bağlantıyı **Geri çek** ile iptal edebilirsin.

## Bir odaya katıl

1. Aldığın bağlantıyı kopyala. `rengine://join/` ile başlar. Tıklamak bir işe yaramaz, bu yüzden kopyala.
2. Başlangıç sayfasında **Odaya katıl** düğmesine bas ya da yukarıdaki **Oda** düğmesine, sonra **Odaya katıl** bölümüne bas.
3. Bağlantıyı **Davet bağlantısı** kutusuna yapıştır, adını yaz ve **Katıl** düğmesine bas.

REngine projeyi bilgisayarına kopyalar ve her şey gelince açar. Bu kopya, odadan ayrıldığında da bilgisayarında kalır.

## Başka ağdaki arkadaşlar

REngine'in internette bir sunucusu yoktur, bu yüzden arkadaşın senin bilgisayarına doğrudan ulaşmalı. Bunun iki yolu var. İkisi de ağında bir şeyi değiştirir, o yüzden bir yetişkinden veya bu işi bilen birinden yardım iste.

- Port yönlendirme: Modem, evini internete bağlayan kutudur. Ayarlarına TCP 47800 portunun senin bilgisayarına gideceği yazılır. Bağlantıda genel adresin olmalı. Genel adres, evinin internette göründüğü adrestir.
- Özel ağ, yani VPN: Ayrı bir program bilgisayarlarınızı aynı evdeymiş gibi birbirine bağlar. Hepiniz aynı programı kullanırsınız. Bağlantıda bilgisayarının bu özel ağdaki adresi olmalı.

Bu adresi odayı açmadan önce gir: **Başka ağdaki arkadaşlar, port** bölümünü aç ve adresi **Bu arkadaşlar için adres (isteğe bağlı)** kutusuna yaz. **Port** da oradadır. Oda zaten açıksa kapat ve adresle yeniden aç.

Bazı internet sağlayıcıları sana ait bir genel adres vermez. O zaman yalnızca özel ağ işe yarar.

Yönlendirilen bir port, bütün internetin REngine'in kapısını çalabilmesi demektir. İçeri yalnızca bağlantısı olan girer. Yine de işin bitince yönlendirmeyi kaldır.

## Aynı anda çalışın

**Odadakiler** kartı herkesi gösterir. Diğerlerinin nereye baktığını ve neyi seçtiğini sahnede görürsün. Kartta birine tıklayıp yanına gidebilir ya da onun görünümünü izleyebilirsin. Kendi kameranı oynatınca izleme biter.

![Aynı sahnede iki kişi: Odadakiler kartı ve seçili nesnenin yanında kişinin adı](../images/tr/room-together.jpg)

### Kim ne yapabilir?

| Yetki | Bu kişi ne yapabilir? |
|---|---|
| **Oda sahibi** | Düzenler, davet eder, yetkileri değiştirir ve kişileri çıkarır |
| **Düzenleyebilir** | Projeyi değiştirir |
| **Yalnızca izleyebilir** | Her şeyi görür, hiçbir şeyi değiştiremez |

Oda sahibi diğerlerini **Birlikte çalışın** penceresinde, **Kişiler** bölümünde görür ve yetkilerini istediği zaman değiştirir. **Çıkar** bir kişinin bağlantısını hemen keser, kullandığı davet de geçersiz olur. Onun bilgisayarındaki kopya kalır.

### İki kişi ve tek nesne

- Sen bir nesneyi sürüklerken başka kimse onu değiştiremez. REngine diğerlerine onu senin taşıdığını söyler.
- Aynı anda farklı şeyleri değiştirirsiniz, örneğin sen adını, arkadaşın rengini: İki değişiklik de kalır.
- Aynı anda aynı şeyi değiştirirsiniz, örneğin ikiniz de rengini: Odaya önce ulaşan değişiklik kalır. Diğer kişiye bir kart gelir, **Benimkini kullan** veya **Onunki kalsın** ile karar verir.
- Ctrl+Z yalnızca kendi değişikliklerini geri alır, diğerlerininkini asla.

## Diğerleri neyi görür, neyi asla görmez?

Diğerleri adını, nereye baktığını, neyi seçtiğini ve ne yaptığını görür, örneğin bir şey taşıdığını veya oyunu denediğini. YZ'ye hangi nesneyi sorduğunu da görürler. Projenin sahneleri, modelleri, resimleri ve sesleri onlara gider.

YZ'nin bir önerisi, sen onaylamadan önce diğerlerinin sahnesinde görünür. Bunu istemiyorsan **Önerilerimi, onaylamadan önce sahnede göster** seçeneğini kapat. Oda sahibi, **Yalnızca izleyenler de önerileri görsün** ile izleyicilerin de görüp görmeyeceğine karar verir.

Sohbetin, YZ hesapların, anahtarların, kredilerin ve [becerilerin](skills.tr.md) diğerlerine hiçbir zaman gitmez. Bilgisayarlar arasındaki bağlantı şifrelidir, yolda kimse okuyamaz.

## Bağlantı koparsa

- REngine yukarıda **Bağlantı yok** yazar ve kendiliğinden yeniden dener, iki deneme arasında en fazla 12 saniye geçer. **Şimdi dene** hemen dener. Karşı taraf sessizce kaybolursa REngine bunu 16 saniye sonra fark eder.
- Çalışmaya devam edebilirsin. En fazla 512 değişiklik bekler ve oda geri gelince gönderilir.
- Bu arada biri aynı şeyi değiştirdiyse **Benimkini kullan** ve **Onunki kalsın** düğmeli kart gelir.
- Bağlantı geri gelmeden odadan ayrılırsan bekleyen değişiklikler yalnızca sendeki kopyada kalır.

## Ayrıl, kapat, geri dön

- Konuk **Odadan ayrıl** düğmesine basar. Kendi kopyası kaydedilir ve kalır.
- Oda sahibi **Odayı kapat** düğmesine basar. Diğerlerinin bağlantısı kesilir, kopyaları onlarda kalır. Oda sahibi REngine'i kapatınca da aynısı olur.
- **Odalarınız** bölümü girdiğin odaları listeler. Oda sahibi **Yeniden aç**, konuk **Geri dön** düğmesini kullanır. **Unut** odanın anahtarını bu bilgisayardan siler. Proje kalır.
- Oda yeniden açılırken portunu başka bir program kullanıyorsa oda yeni bir port alır. REngine bunu oda sahibine söyler. O zaman eski bağlantılar çalışmaz, herkese yeni bir davet gerekir.

## Sınırlar

| Ne? | En fazla |
|---|---|
| Aynı anda odadaki kişiler, oda sahibiyle birlikte | 16 |
| Odaya geri dönebilen kişiler | 64 |
| Aynı anda geçerli olan davetler | 32 |
| Projedeki nesneler | 50.000 |
| Projenin `scene.json` dosyası | 15 MB |
| Tek bir dosya | 64 MB |
| Odanın bütün dosyaları | 512 MB ve 128 dosya |

Yer kalmadıysa artık katılmayan kişileri çıkar. Tek bir davet birkaç kişiyi içeri alabilir. Bir davet fazla oluşturursan en eski davet biter.
