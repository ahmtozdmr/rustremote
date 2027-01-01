<div align="center">

<img src="src-tauri/icons/128x128.png" width="96" alt="RustRemote">

# RustRemote

**Bütün uzak bağlantılarınız tek pencerede.**<br>
SSH, SFTP, RDP, VNC, seri konsol ve web sayfaları sekmelerde, Windows paylaşımları bir tık uzağınızda, arkalarında şifreli bir kasa.

<a href="https://apps.microsoft.com/detail/9PJ9T9NL17GG?hl=tr-tr&amp;gl=TR">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="https://get.microsoft.com/images/tr%20light.svg">
<img src="https://get.microsoft.com/images/tr%20dark.svg" width="220" alt="Microsoft Store'dan indirin">
</picture>
</a>

**Microsoft Store'da ücretsiz.** Microsoft zararlı yazılıma karşı denetler ve imzalar, güncellemeler Store'dan gelir.<br>
<sub>[GitHub](https://github.com/ahmtozdmr/rustremote/releases)'da kurulum dosyası ve portable sürüm, ayrıca [Ubuntu paketi](#linux) de var.</sub>

[![Windows 10 ve 11](https://img.shields.io/badge/platform-Windows_10_%7C_11-0078D4)](https://apps.microsoft.com/detail/9PJ9T9NL17GG?hl=tr-tr&gl=TR)
[![Ubuntu 22.04 ve 24.04](https://img.shields.io/badge/Ubuntu-22.04_%7C_24.04-E95420?logo=ubuntu&logoColor=white)](#linux)
[![Toplam indirme](https://img.shields.io/github/downloads/ahmtozdmr/rustremote/total?label=downloads&color=2EA44F)](https://github.com/ahmtozdmr/rustremote/releases)
[![Rust](https://img.shields.io/badge/built_with-Rust_and_Tauri_2-B7410E?logo=rust&logoColor=white)](#kaynaktan-derleme)
[![MIT veya Apache-2.0](https://img.shields.io/badge/license-MIT_OR_Apache--2.0-2EA44F)](#lisans)
[![Listed on Rustyard](https://rustyard.store/badge.svg)](https://rustyard.store/apps/rustremote/)

[English](README.md) | Türkçe

<a href="https://apps.microsoft.com/detail/9PJ9T9NL17GG?hl=tr-tr&amp;gl=TR">Microsoft Store</a> · <a href="https://rustremote.app/tr/">Web sitesi</a> · <a href="https://github.com/ahmtozdmr/rustremote/releases">İndir</a> · <a href="#neler-yapar">Özellikler</a> · <a href="#güvenlik">Güvenlik</a> · <a href="#kısayollar">Kısayollar</a> · <a href="#bilinen-sınırlamalar">Sınırlamalar</a> · <a href="#kaynaktan-derleme">Derleme</a>

</div>

[![Solda bağlantı ağacı, etkin sekmede SSH terminali](docs/readme/ssh.png)](docs/readme/ssh.png)

<sub>Belgeleme adresleri ve örnek çıktılar kullanan örnek sunucular. Ekran görüntüleri Linux'ta, İngilizce arayüzle alındı; Windows'ta yazı tipleri biraz farklı görünür.</sub>

RustRemote, Windows ve [Ubuntu](#linux) için açık kaynaklı bir uzak bağlantı yöneticisidir. Bağlantıları ve şifreleri şifreli bir kasada saklar; mRemoteNG yerine kullanılmak üzere Rust ve Tauri 2 ile yazılmıştır.

| Hepsi sekmelerde | Şifreleriniz sizde kalır | Geçişi kolay |
|---|---|---|
| Terminaller, dosyalar, uzak masaüstleri ve web sayfaları tek pencerede, klasöre veya panele göre gruplu.<br><br>`Ctrl+K` her yerden istediğiniz hostu bulur. | Kendi bilgisayarınızda Argon2id ve AES-256-GCM ile korunan kasa.<br><br>Her hosta ayrı ayrı yazmak yerine klasör veya Windows domaini başına tek giriş bilgisi ya da Excel'deki cihaz şifreleriniz.<br><br>Hesap yok, kişisel veri gönderilmez. Otomatik şifreli yedek. | mRemoteNG `confCons.xml` dosyasını klasörler, şifreler ve devralma ayarlarıyla içe aktarır.<br><br>CSV içe ve dışa aktarma. Türkçe ve İngilizce arayüz; Almanca, İspanyolca ve Fransızca beta. |

## Neler yapar

| Protokol | Nasıl çalışır |
|---|---|
| **SSH** | Yerleşik terminal (xterm.js, WebGL); istemi, komutları, durumları ve IP adreslerini hiç renk göndermeyen switch'lerde bile renklendirir. Şifre, özel anahtar, SSH ajanındaki anahtarlar (Windows OpenSSH ajanı veya Pageant, özel anahtar uygulamaya hiç gelmez) veya sunucunun sorularıyla giriş (keyboard-interactive, ör. ESXi veya tek kullanımlık kod): kayıtlı şifre yalnızca şifre sorusuna verilir, diğer sorular sekmede size sorulur. Yeni hostun anahtarı gösterilir ve siz kabul edince kaydedilir, sonradan değişirse bağlantı durur ve uyarı çıkar. Yalnızca SHA-1 anahtar değişimi veya CBC şifreleme bilen eski switch'lere de bağlanılır: bu algoritmalar ancak sunucu daha yenisini sunmuyorsa kullanılır ve sekmede belirtilir. Durum çubuğu kullanılan anahtar değişimini ve kuantum sonrası olup olmadığını gösterir. |
| **SFTP** | Aynı SSH oturumu üzerinden yan panel: gezinme, dosya ve klasörleri sürükle-bırak, klasör indirme, çoklu seçim, yeni dosya ve klasör, yeniden adlandırma, silme (klasörler yalnızca boşken). İstenirse ikinci panelde kendi bilgisayarınız veya başka bir sunucu görünür; dosya ve klasörler bilgisayarınıza kaydedilmeden bir sunucudan diğerine kopyalanabilir. Küçük metin dosyaları yerleşik düzenleyicide açılır ve `sudo` ile de kaydedilebilir. Sunucunun desteği otomatik algılanır. Aktarımlar boyut, hız ve kalan süreyle bir kuyrukta bekler; duraklatılabilir, iptal edilebilir, hızı sınırlanabilir ve bağlantı koparsa kaldığı yerden devam eder. Klasör yer imleri, izinler ve sahip, açık iki klasörü karşılaştırma da vardır. |
| **Docker** | SSH hostundaki container'lar tek pencerede: arama, durum ve sağlık, sorunlular üstte. Log ve kabuk, host adı altındaki sekmelerde açılır; log seçtiğiniz satır sayısıyla, canlı ya da değil, zamanlı ya da zamansız başlar. Yeniden başlatma önce sorar. Sunucudaki `docker` komutunu kullanır, kullanıcınız için gerekiyorsa `sudo` ile; sunucuya bir şey kurulmaz, port açılmaz. |
| **Linux servisleri ve logları** | systemd kullanan bir SSH hostunun servisleri tek pencerede: işletim sistemininkiler istenene kadar gizlidir, hatalı olanlar tek tıkla öne gelir, başlatma, durdurma ve yeniden başlatma önce sorar ve birlikte duracakları yazar. Kendinizi dışarıda bırakmamanız için SSH servisi oradan durdurulamaz. Bir servisin veya tüm sunucunun logları düzeye ve zamana göre okunur. Sunucunun `systemctl` ve `journalctl` komutlarını, gerekirse `sudo` ile kullanır; sunucuya bir şey kurulmaz, port açılmaz. |
| **Windows servisleri ve olayları** | Bir Windows sunucusunun servisleri ve olay günlüğü tek pencerede, uzak masaüstü açmadan: Windows'la gelen servisler istenene kadar gizli, çalışması gerekirken duranlar tek tıkla süzülür, başlatma, durdurma ve yeniden başlatma önce sorar, Sistem ve Uygulama günlüklerindeki hatalar metinleriyle görünür. Windows'un kendi arayüzlerini kullanır (port 445 veya 135); sunucuya bir şey kurulmaz. Yalnızca Windows'ta. |
| **RDP** | Gömülü görüntüleyici (IronRDP), Windows'ta sekme içinde Windows'un kendi RDP bileşeni (`mstscax`) veya ayrı pencerede `mstsc.exe`. NLA, iki yönlü metin ve dosya panosu, kopan bağlantıda otomatik yeniden bağlanma; oturumu kapatınca sekme de kapanır. Bağlantı kurulamazsa sekme ne olduğunu ve ne deneyebileceğinizi kısaca yazar. Ortak pano bütün hostlar veya tek bir host için kapatılabilir. Kendi şifresi olmayan hostlar Windows domaininin giriş bilgisini kullanabilir. Dosya kopyalarken sekmenin üstünde ilerleme, hız, kalan süre ve iptal düğmesi bulunur; alt çubuk ilerlemeyi her sekmeden gösterir. |
| **VNC** | Gömülü görüntüleyici, metin için ortak pano ve salt görüntüleme seçeneği. |
| **SMB** | Windows'ta bir hostun `C$`, `D$`, `ADMIN$` veya başka bir paylaşımı, hosta bağlandıktan sonra kasadaki giriş bilgisiyle Dosya Gezgini'nde açılır. İki bölmeli bir pencerede dosyalar bir sunucunun paylaşımından diğerine, bu bilgisayara kaydedilmeden kopyalanabilir. |
| **Web** | Uygulama içinde WebView2 sekmesi veya ayrı Chrome/Edge penceresi. İsteğe bağlı otomatik giriş. Self-signed sertifika kabulü bağlantı başına veya Ayarlar > Genel'den bütün web hostları için açılır ve ayrı bir profilde kalır, diğer sayfaları etkilemez. Sayfanın açtığı pencereler (ör. sunucu yönetim sayfasındaki uzak konsol) aynı oturumla ayrı pencerede açılır. |
| **Seri port (COM)** | Switch'in konsol kablosu terminal sekmesinde açılır; renkler, komut kasası, bölünmüş ekran ve oturum kaydı SSH'taki gibi çalışır. Bilgisayardaki portlar listelenir; hız ve biçim host veya klasör bazında ayarlanır. Durum çubuğundaki **BREAK**, cihaz açılırken başlangıcı durdurur. |

### Switch'ler, eskileri dahil

Cihaz düz metin gönderse bile arayüz durumları, hatalar ve adresler göze çarpar. Yalnızca eski algoritmaları bilen cihazlara da bağlanılır; sekmenin sağ tık menüsünden oturum dosyaya kaydedilebilir.

[![SSH sekmesinde bir switch'in renkli çıktısı, oturum kaydı açık](docs/readme/switch.png)](docs/readme/switch.png)

### Komutlarınız terminalin yanında

`Ctrl+Shift+K` komut kasasını SSH sekmesinin yanında açar; o cihaz türüne ait komutlar önde gelir. 34 cihaz türü için hazır komutlarla başlayın veya kendi gruplarınızda kendi komutlarınızı yazın. Her komutun yanında, uzak masaüstü veya başka bir pencere için kopyalama düğmesi vardır. Komutlar değer sorabilir ve çalışmadan önce son halini gösterir; riskli olduğu bilinenler bir kez daha sorar.

[![SSH sekmesinin yanında komut kasası, arayüz adını soran bir komut açık](docs/readme/commands.png)](docs/readme/commands.png)

### Cihaz şifreleri Excel listenizden

Adresleri, kullanıcıları ve şifreleri Excel veya CSV'den bir kez içe aktarın; kendi şifresi olmayan her host, adresi birebir aynı olan satırı kullanır. Önizleme neyin yeni veya çelişkili olduğunu şifreleri göstermeden bildirir. Listenin tamamı kasada şifrelidir.

[![Ayarlarda cihaz şifreleri listesi](docs/readme/devices.png)](docs/readme/devices.png)

### Dosyalar terminalin yanında

SFTP paneli aynı SSH oturumu üzerinden açılır, ikinci kez giriş gerekmez. Sağ alttaki **SFTP** düğmesiyle veya `Ctrl+Shift+S` ile açılır. Dosyaları veya klasörleri sürükleyip bırakın, oluşturun, yeniden adlandırın, silin; her aktarımın hızını ve kalan süresini izleyin. Linux sunucularda panel, terminalin bulunduğu klasörde açılır. Aktarımlar kuyrukta bekler, duraklatılabilir, hızları sınırlanabilir; bağlantı koparsa sekme yeniden bağlanınca kaldıkları yerden sürerler.

[![Aynı sunucunun SSH terminali yanında SFTP paneli, kuyrukta üç indirme](docs/readme/sftp.png)](docs/readme/sftp.png)

Metin ve ayar dosyaları indirilmeden düzenlenebilir: dosyaya sağ tıklayıp **Düzenle**'yi seçin. Dosya bu arada sunucuda değiştiyse üzerine yazmadan önce size sorulur.

[![Sunucudaki bir ayar dosyası düzenleyicide açık](docs/readme/editor.png)](docs/readme/editor.png)

### Başka bir sunucunun arkasındaki hostlar

Bazı hostlara yalnızca bir SSH sunucusundan ulaşılır. O sunucuyu hostun özelliklerinde, içindeki bütün hostlar için de klasörün özelliklerinde bir kez **Jump sunucusu** olarak seçin. Sonra çift tıklama SSH, SFTP, RDP, VNC ve web sayfalarını kendiliğinden onun üzerinden açar; durum çubuğunda sunucunun adı yazar.

[![İçindeki bütün hostlar için jump sunucusu seçilmiş bir klasörün özellikleri](docs/readme/jump.png)](docs/readme/jump.png)

Listenizde olmayan bir veritabanı veya sayfa için port yönlendirin: SSH hostuna sağ tıklayıp **Araçlar > Port yönlendir**'i seçin, kopyaladığınız adresi kendi programınızda kullanın.

[![İkisi açık, biri kapalı üç tünelle SSH port yönlendirme](docs/readme/forward.png)](docs/readme/forward.png)

### Sunucudaki Docker container'ları

SSH hostuna sağ tıklayıp **Araçlar > Docker**'ı seçin. Sorunlu container'lar en üstte durur. Log veya kabuk sekmede açılır, pencere yanında açık kalır.

[![Bir sunucunun container'ları, arkadaki sekmede birinin logu](docs/readme/docker.png)](docs/readme/docker.png)

### Linux ve Windows sunucularının servisleri

Sunucuda ne çalışıyor, ne hata vermiş görün; komut yazmadan, uzak masaüstü açmadan başlatın, durdurun veya yeniden başlatın. Listede sizin kurduğunuz servisler durur, işletim sistemininkiler siz isteyene kadar gizlidir. Bir şey durmadan önce size sorulur ve onunla birlikte duracaklar gösterilir. Sunucuya bir şey kurulmaz.

**Linux:** SSH hostuna sağ tıklayıp **Araçlar > Servisler ve loglar**'ı seçin. **Log** düğmesi servisin yazdıklarını gösterir; bütün sunucunun loglarında da arama yapılır, düzeye ve zamana göre süzülür. systemd kullanan sunucular içindir.

[![Bir Linux sunucusunun servisleri, ikisi hatalı](docs/readme/linux-services.png)](docs/readme/linux-services.png)

**Windows:** Windows hostuna sağ tıklayıp **Araçlar > Servisler ve olay günlüğü**'nü seçin. Çalışması gerekirken duranlar kırmızıdır. İkinci sekmede Sistem ve Uygulama günlüklerindeki hatalar metinleriyle görünür. Yalnızca Windows'taki RustRemote'ta, sunucuda yönetici olan bir girişle çalışır.

[![Bir Windows sunucusunun servisleri, otomatik olan ikisi çalışmıyor](docs/readme/windows-services.png)](docs/readme/windows-services.png)

İki menü de Gelişmiş modda görünür; `Ctrl+K` ile her modda bulunur.

### Windows paylaşımları Dosya Gezgini'nde

Bir hosta RDP veya VNC ile bağlanın, sonra hosta veya sekmesine sağ tıklayıp `C$`, `D$`, `ADMIN$`, tüm paylaşımlar veya seçtiğiniz bir paylaşımı açın. RustRemote o hostun kayıtlı bilgileriyle giriş yapar; sürücü eşlenmez, Windows'a şifre kaydedilmez.

[![Bir Windows hostunun sağ tık menüsünde paylaşımları](docs/readme/smb.png)](docs/readme/smb.png)

Aynı menüdeki **Başka sunucuya kopyala**, bağlı iki sunucunun paylaşımlarını yan yana açar. Dosya ve klasörler bu bilgisayara kaydedilmeden birinden diğerine gider.

[![Yan yana iki dosya sunucusu, birinden diğerine dosya kopyalanırken](docs/readme/smbcopy.png)](docs/readme/smbcopy.png)

### Uzak masaüstü sekmenin içinde

VNC ve RDP oturumları terminallerinizle aynı pencerede açılır. Windows'ta RDP için sekme içinde sistemin kendi bileşeni veya ayrı bir `mstsc.exe` penceresi de seçilebilir. Görüntüdeki bir VNC oturumudur.

[![Sekmede VNC ile açılmış Linux masaüstü](docs/readme/vnc.png)](docs/readme/vnc.png)

### Host iki tuşla bulunur

`Ctrl+K` bağlantılarda ve komutlarda arar. Denetlenen hostun noktası ona ulaşılıp ulaşılamadığını gösterir: yeşil çevrimiçi, turuncu cihaz açık ama servisi yanıt vermiyor, kırmızı yanıt yok demektir.

[![Hostları protokol, adres ve durumla listeleyen komut paleti](docs/readme/search.png)](docs/readme/search.png)

Listenin altındaki kutu hostları ad, adres, etiket veya açıklamayla bulur. Yazdığınız harfler sonuçlarda işaretlenir, seçtiğiniz host listede sarı kalır.

[![Host listesinin altındaki arama kutusu, iki sonuç ve işaretli harfler](docs/readme/find.png)](docs/readme/find.png)

### Silinen geri gelir

Sildikten hemen sonra **Geri al**'a basın veya 30 gün içinde ana menüden **Silinenler**'i açın. Host ve klasörler şifreleri ve ayarlarıyla yerlerine döner.

[![Silinen host ve klasörler, kalan günleriyle](docs/readme/deleted.png)](docs/readme/deleted.png)

### Liste elle yazmadan dolar

IP tarayıcı bir subnette hangi hostların yanıt verdiğini adları ve açık portlarıyla gösterir, zaten listenizde olanları işaretler. Diğerlerinden istediklerinizi seçip bir klasöre eklersiniz. Yalnızca yetkili olduğunuz ağları tarayın.

[![IP tarayıcıda bir subnetin hostları, açık portları ve seçilmiş üç host](docs/readme/ipscan.png)](docs/readme/ipscan.png)

Sanal makineler, yalnızca okuma yetkisi olan bir girişle Proxmox VE, Proxmox Datacenter Manager, VMware ve Nutanix'ten okunabilir. Görüntüde üç cluster'lı bir Datacenter Manager var.

[![İçe aktarma penceresinde üç Proxmox cluster'ının sunucuları ve sanal makineleri](docs/readme/import.png)](docs/readme/import.png)

### Koyu veya açık

Klasikten neon ışığa ve sol şeride beş görünüm var, her biri her temayla kullanılır. Klasik dışındakiler bir başlangıç sayfasıyla açılır: son hostlar, çalışma alanları ve bütün hostların durumu. Birçok tema var, isterseniz sistem teması izlenir. Terminalin renk paleti ayrıca seçilebilir. Özellikler paneli seçili hostu ayrı pencere açmadan düzenler.

[![Neon görünümün başlangıç sayfası: son hostlar ve bütün hostların durumu](docs/readme/start.png)](docs/readme/start.png)

[![Özellikler paneli açık, açık tema](docs/readme/light.png)](docs/readme/light.png)

### Bütün özellikler

Yeni kurulumlar **Basit** modda açılır. Bu mod çoğu kişinin ihtiyaç duymadığı ağ araçlarını, birden çok hosta komut göndermeyi ve az kullanılan ayarları gizler. Ayarlar penceresinin sol üstündeki veya ana menüdeki **Basit / Gelişmiş** seçimiyle hepsi görünür. `Ctrl+K` gizli bir aracı her iki modda da adıyla bulur, değiştirdiğiniz ayarlar görünür kalır.

<details>
<summary><b>Düzen ve arama</b></summary>

- Klasörlü bağlantı ağacı: sürükle-bırak, favoriler, son bağlananlar.
- Durum noktaları: çevrimiçi host yeşil; cihaz açık ama servis portu kapalı veya sessizse turuncu; yanıt yoksa veya ad bulunamıyorsa kırmızı; henüz denetlenmediyse gri. Host tıklayınca, klasör sağ tık menüsündeki **Durumu kontrol et** ile denetlenir; otomatik denetim Ayarlar > Genel bölümünden açılana kadar kapalıdır. Kapalı bir klasör, kaç hostunun çevrimiçi olduğunu gösterir.
- Host veya klasör için jump sunucusu: SSH, SFTP, RDP, VNC ve web sayfaları, Docker, birden çok hosta komut ve yapılandırma yedeği onun üzerinden gider. Aynı sunucunun arkasındaki bütün hostlara tek giriş yeter, son sekmeden kısa süre sonra kapanır. Jump sunucusunun da kendi jump sunucusu olabilir, art arda en çok beş. Sunucu listede yoksa veya reddederse hata görürsünüz; uygulama onun yerine hiçbir zaman doğrudan bağlanmaz. Ayar Gelişmiş modda, Basit modda ise diğer alanların arasında görünür.
- Host ve klasör etiketleri; klasörün etiketi içindeki bütün hostlarda geçerlidir. Arama kutusunda `#etiket` ile bulunur.
- Akıllı klasörler `ssh + #proxmox + 10.20.*` gibi bir kurala uyan hostları gösterir; `|` veya, `-` değil demektir.
- Renkler: bir klasöre veya hosta sağ tıklayıp **Ad, renk, etiket, tür > Renk**'i seçin. Hostlar klasörünün rengini alır, sekmelerinde de görünür.
- Klasörden devralınan ayarlar: kullanıcı adı, şifre, protokol ve protokol seçenekleri.
- Ağacın altındaki arama kutusu hostu adından, adresinden, etiketinden veya açıklamasından bulur ve seçileni klasöründe gösterir, her yerden `Ctrl+K` komut paleti açılır.
- Ağaçta ve klasörlerde host sayıları.
- Ekip listeleri: eşitlenen SharePoint kitaplığında, ağ klasöründe veya SFTP sunucusunda duran ortak ve şifreli host listesi. Ekip arkadaşları davet dosyası ve kodla katılır, listeyi yöneticiler değiştirir, diğerleri değişiklik önerebilir, silinenler geri alınabilir. Cihazda tek olan hesapların (iDRAC, depolama) şifreleri gruplarla paylaşılabilir; kişiler şifreyi görmeden bağlanır. Tek yöneticinin bilgisayarı kaybolursa liste, ayrı bir dosyadaki yedek anahtarla kurtarılır. Ayarlar > Genel > Ekip listelerini göster ile açılır. [Nasıl çalışır, sınırları nedir](docs/team-list.md) (İngilizce).
- Panele veya klasöre göre gruplanan, grubu içinde sürüklenerek sıralanan sekmeler; sekme menüsünde yeniden bağlanma ve toplu kapatma.
- Dosya aktarımı sürerken paneli, sekmeyi veya uygulamayı kapatmak ve yeniden bağlanmak onay ister; onaylanırsa yarım dosyalar silinir.
- İki SSH terminali yan yana veya alt alta: sekme menüsünden, durum çubuğundan veya hostun menüsünden. `Ctrl+Shift+E` diğerine geçer.
- Çalışma alanları: açık sekmeleri "Sabah kontrolü" gibi bir adla kaydedin, sonra sıraları, bölünmüş terminalleri ve SFTP panelleriyle birlikte açın. Durum çubuğundan, menüden, başlangıç sayfasından veya `Ctrl+K` ile açılır.
- SSH sekmesini kendi penceresine alma, örneğin ikinci monitör için: sekme menüsünden veya sekmeyi pencerenin dışına sürükleyerek. Bağlantı ve çalışan program sürer. Pencere kapanınca terminal geri gelir.
- Host başına tek sekme: açık bir hosta yeniden tıklamak mevcut sekmesine geçer; SSH'ta sağ tık ile ikinci sekme açılabilir.
- Birden çok hostu birlikte düzenleme: satırları `Ctrl` veya `Shift` ile tıklayarak seçip `F2`'ye basın. Klasör, kullanıcı adı, panel, ikon, port ve protokol ayarları birlikte değişir; yalnızca işaretledikleriniz değişir, kaydetmeden önce etkilenen host sayısı görünür ve son değişiklik geri alınabilir. Şifreler bu yolla hiç değişmez.
- Bir klasördeki tüm bağlantıları tek seferde açma.
- Domain girişleri: istediğiniz kadar Windows domaini için birer kullanıcı ve şifre. Kendi şifresi olmayan RDP hostu domaininin kaydını kullanır; yalnızca tam eşleşme geçerlidir. Hangi bilgiyle girileceği Özellikler panelinde görünür.
- Cihaz şifreleri: `IP, host adı, kullanıcı, şifre` satırlarını Excel veya CSV'den içe aktarın. Kendi şifresi olmayan host, adresi birebir aynı olan satırı kullanır; birden çok kullanıcı varsa siz seçersiniz, şifreler sırayla denenmez. Adres ve kullanıcılar dahil listenin tamamı şifrelidir ve ana şifre gerektirir.
- Varsayılan giriş: kendi bilgisi olmayan bütün hostlar için tek giriş. Şifresi yalnızca kendi kullanıcı adıyla gönderilir; başka kullanıcı adı olan host şifre sorar. Değiştirdiğinizde uygulama, eski şifreyi kendi üzerinde saklayan host ve klasörleri listeler ve işaretlediklerinizi günceller.
- Yinelenen hostlar (ana menü > Araçlar): adresi, protokolü ve portu aynı olan kayıtlar klasörü, kullanıcı adı ve kendi şifresi olup olmadığıyla yan yana görünür. Kendiliğinden hiçbir şey silinmez.
- Silinenler (ana menü): silinen host ve klasörler 30 gün boyunca eski klasörüne, şifresi ve ayarlarıyla geri alınabilir. Kasada şifreli saklanır, yedek dosyasına girmezler.
- Eksik kullanıcı adı veya şifre: SSH ve RDP sekmeleri kayıtlı olmayanı sorar, isterseniz kasaya kaydeder.
- Durum çubuğu: TCP gecikmesi, bağlantı süresi, RDP çözünürlüğü ve SFTP düğmesi.
- Kaydetmeden bağlanma (`Ctrl+Shift+Q`): `kullanici@sunucu:port`, `ssh://`, `rdp://`, `vnc://`, `https://`, `COM3`.

</details>

<details>
<summary><b>Araçlar</b></summary>

- TCP Port Testi: bir hosta sağ tıklayıp Araçlar altından veya Araçlar panelinden tek port, liste ya da aralık (`22,443,8000-8010`, en çok 64 port) denenir. Sonuç açık, kapalı veya zaman aşımıdır.
- Şifre üreteci, Araçlar panelinde açık oturumun yanında ve `Ctrl+K` içinde: uzunluğu ve karakter türlerini seçin; 0 ve O gibi birbirine benzeyenler kullanılmaz. Şifre hiçbir yere kaydedilmez.
- IP tarayıcı: listenin üstündeki **+** düğmesinden veya port testine bir subnet yazarak açılır. `192.168.1.x` gibi tek bir subneti, bir seferde en çok 256 adresi tarar; yanıt veren hostları adları ve açık portlarıyla (SSH, RDP, VNC, web, Proxmox VE, Prism veya kendi yazdığınız portlar) listeler. Klasöre eklenecekleri siz seçersiniz, zaten listede olanlar işaretlidir. Hızı sınırlıdır, durdurulabilir. Yalnızca yetkili olduğunuz ağları tarayın.
- Ping ve canlı izleme: bir hosta, klasöre veya seçime sağ tıklayıp Ping'i seçin. RustRemote listedeki hostlara birkaç saniyede bir ping atar; kaybı, gecikmeyi, her hostun düşme ve dönme saatini gösterir. Açık pencereye kayıtlı hostlar ve kayıtlı olmayan IP adresleri eklenebilir, hostlar listeden çıkarılabilir veya duraklatılabilir. Host geri gelince haber verebilir, bakım kaydınız için kısa bir metin kopyalar. Ping'e hiç yanıt vermeyen hostun bağlantı portuna bakılır. En çok 250 host izlenir; RustRemote kapanınca durur. Bir yolun MTU değerini bulmak için ping boyutu değiştirilebilir ve parçalama kapatılabilir (DF).
- Şablondan yapılandırma: `{{ip}}` gibi değişkenleri olan bir şablon ve bir Excel veya CSV tablosu, her cihaz için kopyalanacak veya kaydedilecek ayrı bir metin verir. Değeri eksik olan cihaz için metin verilmez. Cihaza hiçbir şey gönderilmez. Şablonlar kasada şifreli saklanır, tablo saklanmaz.
- SSH port yönlendirme: yalnızca bir SSH sunucusunun ulaştığı port bu bilgisayarın `127.0.0.1` adresinde açılır; tarayıcı, veritabanı programı veya Uzak Masaüstü için. Ağdaki başkaları kullanamaz. Tüneller kaydedilir, bağlantı ve veri miktarını gösterir, pencereyi kapatınca açık kalır; durum çubuğunda sayıları görünür.
- Switch veya firewall yazılımı için geçici dosya sunucusu (TFTP). Tek klasördeki dosyaları tek adrese, yalnızca okunur olarak verir ve seçtiğiniz süre dolunca kapanır (en çok iki saat). TFTP'nin kendisinde şifre ve şifreleme yoktur.
- Cihaz türleri: bir hosta veya klasöre switch, firewall ya da sunucu türü verilir; klasördeki hostlar türü devralır. Tür seçilmemişse SSH kimliğinden, addan veya klasör adından tanınmaya çalışılır. Ağ araçları yalnızca ağ cihazlarında, hazır komutlar türe göre görünür.
- Yönetim sayfaları: bir SSH hostuna sağ tıklayıp Proxmox, Proxmox Backup, Proxmox Datacenter Manager, iDRAC/iLO, ESXi, Nutanix Prism, FortiGate veya Palo Alto sayfasını ya da yazdığınız bir adresi sekmede açın. Seçim hatırlanır, bütün bir klasöre de verilebilir. Giriş için cihaz şifrelerindeki web satırı kullanılır; hostun kendi adresindeki `https` sayfada SSH girişi de kullanılabilir.
- Dosya Gezgini'nde paylaşımlar (Windows): bir hosta RDP veya VNC ile bağlandıktan sonra hosta veya sekmesine sağ tıklayarak `C$`, `D$`, `ADMIN$`, tüm paylaşımlar veya seçtiğiniz bir paylaşım, o hostun kayıtlı bilgileriyle açılır. Windows'ta sürücü eşlenmez, bilgi kaydedilmez; bağlantı aynı menüden kapatılabilir. TCP 445 portu erişilebilir olmalıdır. Ayarlar > Paylaşımlar (SMB) altında şifreleme zorunlu tutulabilir veya paylaşımlar kapatılabilir.
- İki sunucu arasında kopyalama (Windows, SMB): bağlı iki sunucunun paylaşımlarını gösteren pencerede dosya ve klasörler iki yöne de düğmeyle veya sürükleyip bırakarak kopyalanır. Veri bu bilgisayarın belleğinden ve ağından geçer, diskine yazılmaz. Pencereyi kapatsanız da kopya sürer, ilerlemesi alt çubukta görünür; RustRemote'u kapatmak ise kopyayı iptal eder, önce size sorulur. Var olan dosyalar değiştirilmeden önce bir kez sorulur; bir dosya ancak kopyası tamamlanınca değişir, yarım kalan kopya silinir.
- Tracert: bir hosta veya sekmesine sağ tıklayıp Araçlar > Tracert'i seçin. Hosta giden yol RustRemote'un içinde adım adım görünür; her adımın adresi, adı ve üç süresi yazılır. Yoldaki kayıtlı hostlar listenizdeki adlarıyla görünür. Araçlar panelinden kayıtlı olmayan bir adres için de açılır. Sonuç metin olarak kopyalanabilir. Yalnızca IPv4.
- Her hostun sağ tık menüsünde, Araçlar altında harici araçlar: WinBox veya Wireshark gibi kendi programlarınızı ekleyebilirsiniz. Hostun adresi, portu, kullanıcı adı, domain'i ve adı `{{host}}` gibi değişkenlerle programa verilir; program, bitince açık kalan bir komut penceresinde de çalışabilir. Şifre için bilerek değişken yoktur.
- Sunucudaki dosyalar için metin düzenleyici: satır numaraları, bul ve değiştir, `Ctrl+S` ile kaydetme, LF veya CRLF satır sonu. En çok 2 MB, UTF-8 metin. Kullanıcının yazma izni yoksa sunucuda hiçbir şey değişmez, düzenlemeleriniz açık kalır ve `sudo` ile kaydetme önerilir.
- Çoklu komut (broadcast): bir komutu veya yazdıklarınızı birden çok SSH sekmesine gönderme. Sekmeler Araçlar panelinden veya sekme menüsünden tek tek dışarıda bırakılabilir; komutun gittiği sekmeler işaretlidir.
- Sekme açmadan birden çok hostta komut: hostları seçim, klasör, akıllı klasör veya kuralla belirleyin, adres, kullanıcı ve komut listesine bakıp onaylayın. Onaydan önce hiçbir hosta bağlanılmaz. Riskli komutta host sayısı yazılır ve önce tek hostta denenebilir. Tablo her hostun sonucunu gösterir, aynı çıktıları birleştirir ve CSV olarak kaydedilebilir.
- Ağ cihazlarının yapılandırma yedeği: Huawei, Juniper, Cisco, FortiGate ve Palo Alto cihazlarını veya bütün klasörleri bir listeye ekleyin, tek düğmeyle yedek alın. Liste kalır, her cihazın son sonucu yanında yazar; ağaçta seçtiğiniz cihazlar da aynı pencerede açılır. Her marka için tek bir okuma komutu gönderilir ve bu komut başlamadan önce gösterilir; cihazda hiçbir ayar değişmez. Yapılandırmalar şifreli saklanır, yalnızca değişiklik olunca yeni sürüm eklenir (cihaz başına en çok 10) ve değişen satırlar bölümleriyle birlikte gösterilir. Ana şifre gerektirir.
- Günlük yapılandırma yedeği (varsayılan olarak kapalı): bir anahtarı açın, RustRemote uygulama ve kasa açıkken aynı listeyi günde bir kez kendiliğinden okur. Değişen satırlar gün gün listelenir, durum çubuğu kaç cihazın değiştiğini söyler. Kaçan gün bir sonraki açılışta tamamlanır. Hiçbir şey sormaz ve yeni bir SSH sunucu anahtarını kabul etmez. Bir cihazın reddettiği giriş öbür cihazlarda denenmez, böylece hesap kilitlenmez.
- Yedeklenen yapılandırmalarda arama ve denetim, hiçbir cihaza bağlanmadan: "VLAN 120" araması `100 to 130` gibi aralıkları da bulur. Denetim basit kurallara bakar (satır bulunmalı veya bulunmamalı): Telnet, şifresiz web yönetimi, SNMP'de `public` ve `private` adları, NTP, syslog ve kendi kurallarınız. Her sonuçta hangi tarihli yedeğe bakıldığı yazar.
- Değişiklik öncesi ve sonrası: bir cihazın veya klasörün arayüzlerini, komşularını, BGP ve OSPF durumunu, rota ve MAC sayılarını okur, değişiklikten sonra yeniden okur ve yalnızca farkları gösterir. Programın tanımadığı satırlar cihazın yazdığı gibi görünür. Son 20 değişiklik şifreli saklanır.
- Cihaz envanteri: model, seri numarası, yazılım sürümü ve çalışma süresi tek listede, yığın ve kümelerde her ünite için. Verilen sürümden eski cihazları bulur, CSV olarak kaydeder.
- Portlar ve komşular: "Bu cihaz nereye takılı?" bir IP veya MAC adresinin takılı olduğu switch, port ve VLAN bilgisini switchlerinizin tablolarından bulur ve hostun bulunduğu klasörden başlar; switch ve firewall terminallerinin yanındaki panel cihazın portlarını komşuları, hataları ve açıklamalarıyla listeler. Huawei, Juniper, Cisco IOS ve NX-OS, Arista, HPE Comware, Aruba, FortiGate ve Palo Alto. Yalnızca okuma komutları gönderilir ve bunlar başlamadan önce gösterilir; okunanlar yalnızca bellekte durur.
- Firewall'a kural sorma: kaynak, hedef ve port yazın; FortiGate, Palo Alto veya Juniper SRX hangi kuralın uygulanacağını söyler. Trafik üretilmez, gönderilecek komut önce gösterilir. FortiGate'te kuralın adı ve ne yaptığı, varsa yapılandırma yedeğinden eklenir. Zaman aşımına uğrayan bir port testinden de açılır.
- FortiGate'te paket yakalama: paketler arayüz adı ve yönüyle bir Wireshark dosyasına (`.pcapng`) yazılır, ayrı dönüştürme aracı gerekmez. En çok 5.000 paket ve 10 dakika; sınıra gelince firewall'da da durur.
- Komut kasası (`Ctrl+Shift+K`): hazır ve kayıtlı komutlar SSH sekmesinin yanında, o cihaz türüne ait olanlar önde. Komuta tıklayıp çalıştırın veya yanındaki düğmeyle kopyalayın; SSH sekmesi yokken kasa kopyalama için kenar çubuğunda açılır, önde uzak masaüstü varsa Windows komutları başta gelir. **Yeni grup**, her satırda bir komut olan yapıştırılmış bir listeyi ve hangi hostlar için olduğunu belirten kelimeleri alır; gruplar yeniden adlandırılabilir, birleştirilebilir, silinebilir ve dosya olarak başkasına verilebilir. Komutlar değer sorabilir (`{{container}}`, `{{satır=100}}`), çalışmadan önce son halini gösterir ve riskli olarak biliniyorsa bir kez daha sorar. Cihaz `---(more)---` gibi bir sayfalayıcıda beklerken hiçbir şey gönderilmez. Üç kategoride 34 cihaz türü için yalnızca bilgi okuyan 617 hazır komut: ağ ve güvenlik duvarı (Huawei, Juniper, Cisco, FortiGate, Palo Alto, HPE, Aruba, Arista, Extreme, MikroTik ve diğerleri), sistem (Proxmox/Ceph, Docker, Kubernetes, Linux, Windows Server, ESXi, Nutanix, iDRAC) ve veritabanı (PostgreSQL, MySQL/MariaDB, SQL Server, Redis, MongoDB). Her tür veya bütün bir kategori Ayarlar > Komut kasası bölümünden açılıp kapatılır. Bir üreticinin komutunu aramaya yazınca, örneğin `show ip arp`, diğerlerindeki karşılığı da görünür.
- Terminal şifre sorunca (`sudo`, `su`) bir düğme hostun kayıtlı şifresini yazar. Şifre terminalde ve oturum kaydında görünmez.
- Güvenli yapıştırma: birden çok satır önce bir pencerede açılır; cihaz, metin ve bir şeyi durdurabilecek ya da silebilecek satırlar görünür. Satır satır gönderilebilir; cihaz hata, uyarı veya soru yazarsa durur. Ayarlar > Terminal: her zaman, Linux sunucular dışında veya hiçbir zaman.
- Geri alma sayacı: `commit confirmed` (Juniper) ve Huawei, Cisco, FortiGate'teki benzer komutlardan sonra alt çubuk, cihazın değişikliği geri alacağı ana kadar sayar; bağlantı kopsa da sürer. Kaydedilmemiş değişiklik, sekme kapanmadan önce hatırlatılır.
- Terminalde bir adres seçin: alt çubuk MAC adresinin üreticisini ve diğer yazılışlarını, IP adresinin hostunu gösterir. Üretici listesi uygulamanın içindedir. IPv4 ve IPv6 için IP hesaplama Araçlar panelindedir.
- Terminalde arama (`Ctrl+Shift+F`): bütün geçmişte (varsayılan 5.000 satır, Ayarlar > Terminal > Terminal satır sınırı ile 100.000'e kadar), büyük/küçük harf ve regex seçenekleriyle; arama açıkken gelen yeni çıktı da aranır.
- Terminaldeki web adresleri `Ctrl` + tık ile tarayıcıda açılır. Gerçekte açılacak adres önce gösterilir.
- Renkli terminal: istem, yazılan komut, hata, uyarı, up ve down gibi sözcükler ve IP adresleri sunucu hiç renk göndermese de (switchler) renklenir. Sunucunun kendi renkleri, tam ekran programlar, kopyalanan metin ve oturum logu değişmez. Ayarlar > Terminal bölümünden kapatılabilir.
- SSH oturum kaydı: terminal çıktısı dosyaya yazılır, klavye girişi kaydedilmez. Varsayılan kapalıdır; SSH sekmesinin sağ tık menüsü oturum sürerken yalnızca o sekme için açıp kapatır, kayıt açıkken sekmede bir simge görünür. İsterseniz her satırın başına tarih ve saat yazılır.
- Her cihazın kayıtları, adını cihazdan ve adresinden alan kendi klasöründedir. Kayıt dosyasının başında cihazın adı, IP adresi, port, kullanıcı ve başlangıç zamanı yazar.
- Kendiliğinden başlayan kayıtların sınırı: boyutu veya satır sayısı dolan dosya yenisinde sürer (10 MB veya 100.000 satır); toplam boyut (1000 MB) veya seçeceğiniz süre aşılınca en eskileri silinir. Elle başlattığınız kayıtların sınırı yoktur ve hiç silinmezler.
- Oturum kayıtları uygulama içinde: bağlantılarınızın adlarıyla hosta göre listelenir, hepsinde veya birinde arama yapılır; bir sonuca tıklayınca kayıt o satırda açılır. Ana menüdeki Araçlar'dan, SSH hostunun sağ tık menüsünden veya alt çubuktaki simgeden açılır.

</details>

<details>
<summary><b>Kasa ve yedekleme</b></summary>

- Tek seferlik kurtarma anahtarı, otomatik kilit, Windows Hello ile açma ve isteğe bağlı şifresiz mod. Her şeyin nasıl korunduğu [Güvenlik](#güvenlik) bölümünde anlatılır.
- Otomatik şifreli yedek (`.rustbackup`): günlük veya haftalık, son N dosya saklanır. Komut kasası, harici araçlar, cihaz şifreleri, çalışma alanları, akıllı klasörler, şablonlar, denetim kurallarınız, her cihazın en yeni yapılandırması ve uygulama ayarları da yedeğe girer. Ekip listeleri, liste yöneticisinin anahtarı, Windows Hello kaydı ve envanter girmez. Geri yüklerken ayarları almak isteyip istemediğiniz sorulur; yedekteki harici programlar ve gevşeyecek güvenlik ayarları gösterilir, ancak siz onaylarsanız alınır. Yedek şifresi kasa şifresinden ayrıdır. Her yedek yazıldıktan sonra yeniden açılıp denenir; Ayarlar > Yedekleme içinde kaç host bulunduğu görünür, açılmayan bir yedek eskisinin yerini almaz.

</details>

<details>
<summary><b>Aktarma ve görünüm</b></summary>

- mRemoteNG `confCons.xml` içe aktarma: klasörler, şifreler, paneller ve devralma ayarları. RAW hostlar portuna göre çevrilir.
- CSV içe ve dışa aktarma, şifreli `.rustbackup` dışa aktarma ve geri yükleme. Her şey ya da alt klasörleriyle tek bir klasör, sağ tık menüsünden de, dışa aktarılabilir.
- Proxmox VE, Proxmox Datacenter Manager, VMware (vCenter veya tek bir ESXi sunucusu) ve Nutanix'ten (Prism Central veya Prism Element) içe aktarma: sunucuları, sanal makineleri ve konteynerleri okur, yeni, değişmiş ve artık görünmeyenleri gösterir, yalnızca seçtiklerinizi alır; hiçbir şey silinmez. Yalnızca okuma yetkisi olan bir giriş yeterlidir (`PVEAuditor`, Datacenter Manager'da `Auditor`, `Read-only`, `Viewer`). Sanal makinelerin adresleri QEMU misafir ajanından, VMware Tools'tan ve Prism'den gelir. İçe aktarırken adlar değiştirilebilir, sonraki okumalar bu adları korur. Datacenter Manager, adresteki 8443 portundan tanınır (`192.168.1.20:8443`). Bütün cluster'larını birlikte gösterir ama misafir ajanındaki adresleri vermez; bunlar her cluster'dan kendi girişiyle okunur. İçe aktarma, listenin üstündeki **+** düğmesinden ya da vCenter, ESXi, Prism veya Proxmox hostunun kendisine sağ tıklayarak açılır; web hostu olarak kayıtlıysa da.
- Beş görünüm (Klasik, Sade, Neon, Kabin, Neon Kabin): Ayarlar > Tema ve görünüm. Klasik dışındakilerde son bağlandığınız hostları ve bütün hostların durumunu gösteren bir başlangıç sayfası var.
- Her görünüm için birçok koyu ve açık tema, sistem temasını izleme, terminal yazı tipi seçimi, terminale özel renk paleti (Ayarlar > Terminal).
- Türkçe ve İngilizce arayüz, beta olarak Almanca, İspanyolca ve Fransızca: Ayarlar > Genel > Dil. Beta metinlerini henüz anadili bu diller olan biri okumadı; gördüğünüz hataları [issue](https://github.com/ahmtozdmr/rustremote/issues) ile bildirin.
- Aynı anda tek kopya: RustRemote açıkken yeniden başlatılırsa açık pencere öne gelir. Kurulu, portable ve Microsoft Store sürümlerinin verileri ayrıdır, birbirlerini etkilemezler. Ayarlar > Genel'den kapatılabilir.
- Açılışta kısık lamba sesiyle yanan bir neon tabela sizi karşılar. Herhangi bir tuş veya tıklama geçer; tabela ve ses Ayarlar > Genel'den kapatılabilir.
- Güncelleme denetimi: yeni sürüm varsa durum çubuğunda görünür. Kurulu ve portable sürüm açılışta günde en fazla bir kez GitHub Releases'a, Microsoft Store sürümü Store'a sorar. Onay verirseniz uygulama yeni sürümü siz çalışırken indirir, denetler ve ikinci bir sorudan sonra kurar. Yazmaya kapalı klasördeki veya ağ klasöründeki portable sürüm bunun yerine indirme sayfasını gösterir. Kişisel veri gönderilmez; Ayarlar > Genel'den kapatılabilir.
- İsterseniz beta sürümler: Ayarlar > Genel > Beta sürümlerini de al. Varsayılanı kapalıdır, Microsoft Store sürümünde yoktur. Beta, kasanızı ilk kez açmadan önce kopyasını alır. Anahtarı kapatırsanız bir sonraki kararlı sürüm çıkana kadar o betada kalırsınız.

</details>

## Güvenlik

RustRemote sunucularınızın anahtarlarını tutar. Bu bölüm neyi, nasıl koruduğunu ve korumanın nerede bittiğini anlatır. Kod açıktır: buradaki her ifade bu depoda denetlenebilir. Şimdiye kadar bağımsız bir güvenlik denetimi yapılmadı.

### Şifreleriniz nerede

- **Yalnızca bilgisayarınızda.** Hesap, bize ait bir bulut hizmeti veya telemetri yok. Kasa tek bir SQLite dosyasıdır ([yeri](#veriler-nerede-durur)). Tek istisna, oluşturursanız, ekip listesidir: içinde hostlar ve yöneticileri yazarsa cihazların ortak şifreleri vardır, sizin şifreleriniz hiçbir zaman yoktur. Liste yazılmadan önce şifrelenip imzalanır, ortak şifreler ayrıca yalnızca onları kullanabilecek kişiler için şifrelenir ([tasarım ve sınırlar](docs/team-list.md)).
- **AES-256-GCM ile şifreli.** Her şifrenin kendi rastgele nonce değeri vardır ve şifre kendi kaydına bağlıdır; değiştirilen veya yeri değiştirilen veri reddedilir. Anahtar, ana şifrenizden Argon2id ile türetilir (64 MiB bellek, 3 geçiş, 4 hat, rastgele salt). Ana şifrenin kendisi hiçbir yere yazılmaz.
- **Tamamı şifreli olanlar:** adres ve kullanıcılarıyla birlikte cihaz şifreleri listesi, komut kasası, harici araçlar, cihaz yapılandırmaları, denetim kurallarınız ve envanter ile değişiklik öncesi/sonrası için cihazlardan okunanlar.
- **Host listesi de şifrelidir** (0.3.6'dan itibaren, ana şifre varsa): bağlantı ve klasörlerin adları, adresleri, kullanıcı adları ve ayarları, domain adları ve kullanıcıları, etiketler, akıllı klasörler, çalışma alanları, SSH anahtarları ve RDP sertifikaları. Eski sürümün kasası ancak siz onaylarsanız dönüştürülür; ardından 0.3.5 ve öncesi onu açamaz.
- **Dosyada şifreli olmayanlar:** kaç bağlantı ve klasör olduğu ve iç içe dizilişleri, bağlantıların son kullanım zamanı ve uygulamanın kendi ayarları. Ana şifre yoksa host listesi de düz metindir. Oturum kayıtları, uygulama günlüğü ve kasanın eski kopyaları host adı içerebilir; bu yüzden BitLocker gibi bir disk şifrelemesi yine yararlıdır.
- **Dışarıdan yapılan değişiklik fark edilir.** Ana şifre varsa kasa; hostların, klasörlerin, güvenilen sunucu anahtarlarının, domain adlarının ve bağlantıları koruyan ayarların şifreli bir kaydını da tutar. Biri bunları dosyada değiştirirse kasa doğru şifreden sonra da kilitli kalır ve farkları gösterir; ancak siz kabul ederseniz açılır. 0.3.4 ve öncesi bu kaydı tutmaz, o yüzden onlarla yapılan değişiklikler de gösterilir. Fark edilmeyenler: dosyanın tümünün kendi eski bir kopyasıyla değiştirilmesi, etiketler gibi hiçbir sunucuya götürmeyen bilgiler ve ana şifresiz kasadaki her şey.
- **Unutulan ana şifreyi** biz dahil kimse geri getiremez. İsteğe bağlı kurtarma anahtarı 120 rastgele bitten oluşur, bir kez gösterilir ve saklanmaz. Bir kez kullanılır ve ana şifre değişince geçersiz olur.
- **Windows Hello** (varsayılan kapalı) kasayı ana şifre yerine açabilir. Bu durumda kasa anahtarının ikinci bir kopyası, Windows Hello'nun imzasından türetilen bir anahtarla şifrelenerek saklanır; onayınız olmadan dosyada okunacak bir şey yoktur. Bilinmesi gerekenler:
  - **Windows PIN'inizi bilen kişi kasayı da açabilir**; Windows'a eklenen her parmak izi ve yüz de. Zayıf bir PIN, güçlü bir ana şifreyi boşa çıkarır.
  - Windows hesabınızda çalışan başka bir program da aynı Windows Hello sorusunu gösterebilir. Onaylarsanız anahtarı alabilir. RustRemote kilitlendikten sonra bir kez, siz penceresine dönünce sorar. Yalnızca o zaman ya da kendiniz istediğinizde onaylayın.
  - Ana şifre her zaman geçerlidir, 14 günde bir sorulur; değiştirmek, kurtarma anahtarı oluşturmak ve Windows Hello'yu açmak için gerekir. Bunlar uygulamanın kurallarıdır: PIN'inizi bilen ve kendi programını kullanan birini bağlamaz.
  - Kayıt hiçbir yedeğe girmez ve başka bilgisayarda işe yaramaz. Ana şifre değişince Windows Hello kapanır. TPM çipi olmayan bilgisayarda yalnızca kilitlendikten sonra kullanılabilir, program açılırken kullanılamaz.
- **Kilitleme**, elle, boşta geçen dakikalardan sonra (ana şifreli yeni kasada 15) veya Windows ile birlikte, anahtarı bellekten siler, uygulamanın bütün pencerelerini örter ve uygulamadan kopyalanmış şifreyi panodan temizler. Açık oturumlar, port yönlendirme ve dosya aktarımları kilit ekranının arkasında sürer, bu yüzden onlara gereken bilgiler bellekte kalır; kilit açılana kadar yeni bağlantı kurulmaz. **Kilitlerken oturumları da kapat** (Ayarlar > Güvenlik) bunun yerine onları sonlandırır, bu daha güvenlidir. Ayrı `mstsc.exe` penceresi örtülmez. Kasa açıkken anahtarı, Windows izin verdiği sürece sayfa dosyasına yazılmayan bir bellek sayfasında durur; hazırda bekletme (hibernate) ve anahtar kullanılırken oluşan kısa süreli kopyalar bunun dışındadır. Silinen şifrelerin dosyadaki yeri ezilir.
- **Kopyalanan şifreler,** kurtarma anahtarları ve davet kodları Windows pano geçmişine ve bulut panosuna girmez, 30 saniye sonra silinir.

### Bağlantılar nasıl korunur

| Bağlantı | Koruma | Bilmeniz gereken |
|---|---|---|
| **SSH, SFTP** | Şifre gönderilmeden önce sunucunun anahtarı denetlenir. Bilinen bir anahtar değişirse bağlantı uyarıyla durur. | Yeni hostun anahtarı parmak iziyle gösterilir ve yalnızca sizin onayınızla kabul edilir; çok sayıda hostta çalışan işler yenilerin hepsini bir kez sorar. Ayarlar > Güvenlik'ten kapatılırsa ilk anahtar sorulmadan kabul edilir. Eski algoritmalar ancak sunucu daha yenisini sunmuyorsa kullanılır ve sekmede belirtilir. |
| **RDP** | TLS; NLA (CredSSP) varsayılan olarak açık. | Sunucunun sertifikası şifre gönderilmeden önce denetlenir; Ayarlar > Güvenlik altından kapatılabilir. **IronRDP görüntüleyicisi:** bilgisayarınızın güvendiği bir kurumun verdiği sertifika kabul edilir, diğerleri parmak iziyle gösterilir ve yalnızca sizin onayınızla kabul edilir, değişen sertifika uyarı verir. NLA başarısız olursa kendiliğinden NLA olmadan denemez; isterseniz bunu sekmede siz seçersiniz. Kopyaladıklarınızı yalnızca sekmesi öndeyken, kopyalanan şifreleri yalnızca `Ctrl+V` ile öğrenir. **`mstscax`:** Windows sertifikayı doğrulayamazsa sorar. 3389 portundaki bir sunucu için uygulamada kabul ettiğiniz sertifika, `mstscax` ve `mstsc.exe` için Windows'a istisna olarak yazılır; sertifika değişirse yeniden sorulur. Denetim kapalıyken ikisi de her sertifikayı kabul eder. `mstscax` ile, ortak pano açık olduğu sürece panoyu her açık oturum görür. **`mstsc.exe`:** sertifikayı her zaman Windows kendisi denetler. |
| **VNC** | Sunucunun kendi girişi. | Oturumun kendisi şifreli değildir, durum çubuğu bunu yazar. Güvendiğiniz ağlarda, VPN veya jump sunucusu üzerinden kullanın; jump sunucusunda yalnızca oradan hosta kadarki yol şifresiz kalır. |
| **Web** | Sertifikalar doğrulanır. Her sitenin ayrı bir tarayıcı profili vardır, sayfalar uygulamaya komut veremez. | Self-signed sertifika kabulü başta kapalıdır; bağlantı başına veya kendi seçimi olmayan bütün web hostları için (Ayarlar > Genel) siz açarsınız. Otomatik giriş de aynı şekilde açılır ve yalnızca bağlantının kendi adresindeki sayfaları doldurur; varsayılan giriş ve domain girişleri için hostta veya klasöründe açılması gerekir. `http:` sayfasında veya her sertifika kabul edilirken sekme bunu belirtir; orada şifre yalnızca hostta veya klasöründe açtıysanız kendiliğinden doldurulur, yoksa her adres için bir kez sorulur. Gömülü sekmelerde SmartScreen kapalıdır. |
| **Jump sunucusu üzerinden** | Jump sunucusuna SSH ile bağlanılır, onun anahtarı ayrıca denetlenir. Arkasındaki hostun anahtarı veya sertifikası da gerçek adresiyle denetlenir. | Jump sunucusu nereye bağlandığınızı görür. Bir web sayfası veya Windows'un kendi uzak masaüstü onun üzerinden çalışırken bu bilgisayardaki başka programlar aynı yolu kullanabilir, ağdaki başkaları kullanamaz. 0.3.5 ve öncesi bu ayarı bilmez, doğrudan bağlanır. |
| **SMB** | Bağlantıyı Windows kurar. Şifre komut satırında görünmez, Windows'a kaydedilmez. | Şifreleme, Windows ve sunucu ayarlarınıza bağlıdır; Ayarlar > Paylaşımlar (SMB) bölümünde zorunlu yapılabilir. |
| **Proxmox, VMware, Nutanix'ten içe aktarma** | Giriş bilgisi gönderilmeden önce sertifika denetlenir. Windows'un güvenmediği sertifika parmak iziyle gösterilir ve ancak siz kabul ederseniz kullanılır; değişen sertifika uyarı verir. Datacenter Manager girişi cluster'lara hiç gönderilmez. | İlk seferde parmak izini karşılaştırın. Yalnızca okuma yetkisi olan bir giriş kullanın; Proxmox'ta şifre yerine API anahtarını seçin. |

`mstsc.exe` modunda giriş bilgisi, oturum sürerken Windows Kimlik Bilgisi Yöneticisi'nde tutulur, sonra (en geç Windows oturumunuzu kapattığınızda) silinir. Şifre hiçbir komut satırında yer almaz.

### Neyin üzerine kurulu

Korumanın önemli bir bölümü başkalarının yazdığı parçalara dayanır. Bir kısmı RustRemote'un içindedir, bir kısmı sisteminize aittir veya sizin eklediğiniz programlardır.

**Uygulamanın içinde olanlar.** Bunlardaki bir düzeltme size RustRemote'un yeni sürümüyle ulaşır, bu yüzden güncellemeleri kurun.

| Parça | Kütüphane | Bilmeniz gereken |
|---|---|---|
| **SSH, SFTP** | [russh 0.67.1](https://crates.io/crates/russh/0.67.1), [russh-sftp 4.0.0](https://crates.io/crates/russh-sftp/4.0.0) | Rust ile yazılmıştır; arka planda `ssh.exe` veya PuTTY çalışmaz. Sunucu destekliyorsa kuantum bilgisayarlara da dayanması amaçlanan anahtar değişimini (X25519 ile ML-KEM) seçer ve Terrapin saldırısına karşı korur. Bildiğimiz bağımsız bir denetimi yok. |
| **RDP**, IronRDP görüntüleyicisi | [IronRDP 0.19.0](https://crates.io/crates/ironrdp/0.19.0), NLA için [sspi 0.24.0](https://crates.io/crates/sspi/0.24.0) | Devolutions geliştirir, Rust ile yazılmıştır. Yazarları çekirdeğini sürekli rastgele bozuk verilerle sınar (fuzzing). Bildiğimiz yayımlanmış bir denetimi yok. |
| **TLS**: IronRDP, güncelleme kontrolü ve içe aktarmalar | [rustls 0.23.49](https://crates.io/crates/rustls/0.23.49), [ring 0.17.14](https://crates.io/crates/ring/0.17.14) | Yalnızca TLS 1.2 ve 1.3. İkisinin de eski bir sürümünü [2020'de Cure53 denetledi](https://cure53.de/pentest-report_rustls.pdf). |
| **VNC** | [vnc-rs 0.6.1](https://crates.io/crates/vnc-rs/0.6.1) | Küçük bir proje. Sunucunun şifre sorusuna verilen yanıt bizim kodumuzdur; protokol bunun için bugün zayıf sayılan DES'i şart koşar. Bildiğimiz bağımsız bir denetimi yok. |
| **Kasa ve yedekler** | [aes-gcm 0.10.3](https://crates.io/crates/aes-gcm/0.10.3), [argon2 0.5.3](https://crates.io/crates/argon2/0.5.3), SQLite ile [rusqlite 0.44.0](https://crates.io/crates/rusqlite/0.44.0) | AES-GCM kütüphanesinin eski bir sürümünü [2020'de NCC Group inceledi](https://www.nccgroup.com/research/public-report-rustcrypto-aesgcm-and-chacha20pluspoly1305-implementation-review/). Argon2 kütüphanesinin bildiğimiz bağımsız bir denetimi yok. |
| **Ekip listeleri** | [hpke 0.15.3](https://crates.io/crates/hpke/0.15.3), [ed25519-dalek 3.0.0](https://crates.io/crates/ed25519-dalek/3.0.0) | `hpke` kütüphanesinin eski bir sürümü için Cloudflare [kendi incelemesini](https://blog.cloudflare.com/using-hpke-to-encrypt-request-payloads/) yaptı; ücretli bir denetimden geçmedi. |
| **Uygulama penceresi ve terminal** | [Tauri 2.13.1](https://crates.io/crates/tauri/2.13.1), [xterm.js 6.0.0](https://www.npmjs.com/package/@xterm/xterm/v/6.0.0) | Tauri 2.0'ı [2024'te Radically Open Security denetledi](https://github.com/tauri-apps/tauri/blob/dev/audits/Radically_Open_Security-v2-report.pdf). |

Bir kütüphanenin denetimi o günkü sürümü kapsar, RustRemote'un onu nasıl kullandığı hakkında bir şey söylemez.

**Uygulamanın parçası olmayanlar.** Bunları biz değil, yapımcıları güncel tutar.

| Parça | Ne için | Bilmeniz gereken |
|---|---|---|
| **Windows** | `mstscax` ve `mstsc.exe` ile RDP, SMB, Windows Hello, sertifika denetimi | Windows'unuz ne kadar korunuyorsa o kadar korunur: güncellemelerini kurun. |
| **WebView2 Runtime** (Microsoft) | Arayüz ve web sekmeleri | Microsoft Edge temellidir ve [kendiliğinden güncellenir](https://learn.microsoft.com/microsoft-edge/webview2/concepts/evergreen-vs-fixed-version). |
| **WebKitGTK** (Ubuntu) | Linux'ta aynı iş | Ubuntu güncellemeleriyle gelir. |
| **OpenSSH agent, Pageant** | Seçerseniz, içlerindeki anahtarlarla SSH girişi | Özel anahtar agent'ın içinde kalır. |
| **Harici araçlar** | Sizin eklediğiniz programlar | Sizin yetkilerinizle çalışır. RustRemote onları denetlemez. |

**Nasıl güncel kalıyor.** Uygulamadaki her kütüphane, sağlama değeriyle birlikte tek bir sürüme sabitlenir. GitHub hepsini, onların getirdikleri dahil, her gün bilinen açıkların listeleriyle karşılaştırır ([RustSec](https://rustsec.org/) ve npm). Bu yalnızca bildirilmiş açıkları bulur. Yazarlarının artık ilgilenmediği kütüphaneler de orada listelenir; uygulamada böyle birkaç kütüphane var. Yukarıdaki sürüm numaraları her sürümden önce kodla karşılaştırılır, numaralar eskiyse sürüm derlenmez.

### Uygulamanın kendiliğinden yaptığı ağ bağlantıları

[Gizlilik politikasına](PRIVACY.tr.md) da bakabilirsiniz.

- Günde en fazla bir kez GitHub'a yeni sürüm sorar, kişisel veri göndermez. Yeni sürümü yalnızca siz onaylarsanız ve dosya GitHub'ın verdiği SHA-256 değerine uyuyorsa indirip kurar. 0.3.6 sürümünden itibaren dosyada geliştiricinin imzası da aranır. İmza anahtarı GitHub'da olmadığı için projenin GitHub hesabını ele geçiren biri kurulu kopyalara güncelleme gönderemez ([ayrıntılar](docs/releasing.md#signature-for-the-update-inside-the-app)). Microsoft Store sürümü bunun yerine Windows üzerinden Store'a sorar. Ayarlar > Genel'den kapatılabilir.
- Varsayılan olarak kapalı: otomatik host kontrolü açılırsa (Ayarlar > Genel) çevrimiçi/çevrimdışı noktaları için ekranda görünen hostlara TCP bağlantısı açar, yanıt vermeyenlere ping atar (Windows). Tıkladığınız host her durumda kontrol edilir.
- Arayüzü Microsoft'un WebView2 Runtime bileşeni çizer; onun kendi gizlilik koşulları vardır.

### Kasanın dışına çıkan dosyalar

- `.rustbackup` dosyaları kendi şifresiyle, yine Argon2id ve AES-256-GCM kullanılarak şifrelenir.
- Şifreli olmayanlar: şifreleri içeren CSV dışa aktarımları, dosyaya kaydettiğiniz cihaz yapılandırmaları, denetim sonuçları ve envanterler, paket yakalama dosyaları ve SSH oturum kayıtları. Paket dosyası gerçek trafik, belki şifre de içerir ve yalnızca siz kaydedince yazılır. Oturum kaydı sunucunun çıktısını içerir ve varsayılan olarak kapalıdır.
- Web sekmeleri çerezleri veri klasöründeki tarayıcı profillerinde tutar. Gömülü RDP oturumundan kopyalanan dosyalar `%TEMP%` klasöründen geçer ve oturum bitince silinir.
- Uygulama günlüğüne şifre ve pano içeriği yazılmaz. Host adları ve adresler bulunabilir, paylaşmadan önce göz atın. Bir sunucuda başlattığınız veya durdurduğunuz servisler yanındaki `services.log` dosyasına zaman, sunucu, hesap ve sonuçla yazılır, şifre hiç yazılmaz (1 MB, eski iki dosya saklanır). Bu dosyalar şifreli değildir.

### Neye karşı koruyamaz

- Kasa açıkken Windows hesabınızı kullanan bir zararlı yazılıma veya kişiye ve bilgisayarın yöneticisine. Gizli veriler bellekten mümkün olduğunca silinir, ama tarayıcı motoru ve Windows kopya tutabilir.
- Kasa dosyasının kopyasını ele geçiren birine karşı zayıf bir ana şifreye.
- **Şifresiz mod:** kasa uygulamanın içindeki bir anahtarla açılır, yani dosyayı alan herkes şifreleri okuyabilir. Cihaz şifreleri bu modda kabul edilmez.
- Değiştirilmiş bir kurulum dosyasına: GitHub'daki paketlerin Windows sertifikası yok. Yalnızca bu deponun [Releases](https://github.com/ahmtozdmr/rustremote/releases) sayfasından indirin veya uygulamayı, kendi kopyasını imzalayan [Microsoft Store](https://apps.microsoft.com/detail/9PJ9T9NL17GG)'dan kurun.

Kütüphaneler, kod ve geçmiş GitHub'da [otomatik olarak denetlenir](docs/security-checks.md) (İngilizce).

Bir açık mı buldunuz? Herkese açık bir issue yerine [özel olarak bildirin](https://github.com/ahmtozdmr/rustremote/security/advisories/new); GitHub hesabınız yoksa [info@rustremote.app](mailto:info@rustremote.app) adresine yazın. Gerçek şifre veya adres göndermeyin. Ayrıntılar: [güvenlik politikası](SECURITY.md#türkçe).

## İndirme ve kurulum

> **Sorumluluk:** RustRemote ücretsizdir ve hiçbir garanti verilmeden, olduğu gibi sunulur. Yalnızca yetkiniz olan sistemlerde kullanın. Cihazlara gönderdiğiniz komutlar ve kasanızın yedeği sizin sorumluluğunuzdadır. RustRemote; Microsoft, VMware, Fortinet ve adı geçen diğer firmalarla bağlantılı değildir.

Windows 10 veya 11 ve WebView2 Runtime gerekir; WebView2 çoğu sistemde yüklüdür.

### Microsoft Store (önerilen)

**[RustRemote'u Microsoft Store'dan kurun](https://apps.microsoft.com/detail/9PJ9T9NL17GG?hl=tr-tr&gl=TR)**. Ücretsizdir ve GitHub'dakiyle aynı uygulamadır.

- Microsoft [her sürümü](https://learn.microsoft.com/windows/apps/publish/publish-your-app/msix/app-certification-process) yayımlanmadan önce virüs ve zararlı yazılıma, ayrıca Store kurallarına karşı denetler.
- Paketi Microsoft imzalar. Windows bu yüzden SmartScreen uyarısı göstermeden kurar ve değiştirilmiş bir dosyayı fark eder.
- Güncellemeler Store'dan gelir. Her biri önce denetlendiği için GitHub'dakinden sonra gelebilir.

Bu denetim bir güvenlik incelemesi değildir: Microsoft, uygulamanın kasanızı nasıl şifrelediğini incelemez. Bunun nasıl çalıştığı ve sınırları [Güvenlik](#güvenlik) bölümünde yazılıdır; kaynak kodu da burada, okuyabilirsiniz.

### GitHub Releases

[Releases](https://github.com/ahmtozdmr/rustremote/releases) sayfasında Windows için kurulum dosyası ve portable sürüm, Ubuntu için `.deb` paketi bulunur. Bu paketler bir Windows sertifikasıyla imzalı değildir, bu yüzden [Windows uyarı gösterebilir](#windows-uyarı-gösterirse). Size uyan tek bir paketi indirin:

| Paket | Dosya |
|---|---|
| Kurulum, dili sorar | `RustRemote_<sürüm>_x64-setup.exe` |
| Portable | `RustRemote-Portable-<sürüm>-x64.zip` |
| Ubuntu 22.04 ve 24.04 | `RustRemote_<sürüm>_amd64.deb` |

0.3.0'dan itibaren uygulama Windows'ta kendini günceller: durum çubuğundaki yeni sürüme tıklayın. Elle güncellemek için yeni sürümün kurulum dosyasını çalıştırın. Eskisinin üzerine kurulur, kasa ve ayarlar kalır. Eski sürüm MSI ile kurulduysa kurulum onu kendisi kaldırır; Windows bunun için bir kez yönetici izni ister.

<a id="linux-beta"></a>

### Linux

64 bit Intel veya AMD işlemcili Ubuntu 22.04 ve 24.04 içindir. `.deb` dosyasını indirin ve bulunduğu klasörde şunu çalıştırın:

```bash
sudo apt install ./RustRemote_<sürüm>_amd64.deb
```

Henüz denenmeyenler: Windows bilgisayarlara RDP ve seri port. Çalışmayan bir şey olursa `~/.local/share/org.rustremote.app/logs/app.log` dosyasıyla birlikte bir [issue](https://github.com/ahmtozdmr/rustremote/issues) açın.

Windows'takinden farkları:

- Uygulama kendini güncellemez. Yeni `.deb` dosyasını eskisinin üzerine kurun, kasa yerinde kalır.
- RDP yalnızca gömülü görüntüleyiciyle çalışır: ses yoktur, Windows 7 ve Server 2012 gibi eski sistemlere bağlanmaz.
- Windows Hello ve Dosya Gezgini'nde paylaşımlar yoktur.
- iDRAC gibi kendinden imzalı sertifika kullanan web sayfaları sekmede açılmaz. Bunlar için ayrı Chrome penceresini seçin.
- Seri port için yetki gerekir: `sudo usermod -aG dialout $USER`, ardından yeniden oturum açın.
- Otomatik kilit açıksa kasa, siz bir web sekmesinde çalışırken kilitlenebilir.
- Geçici TFTP sunucusu açılmaz, çünkü Linux onun portunu yöneticilere ayırır.

Ubuntu 20.04'te çalışmaz.

### Windows uyarı gösterirse

Bu bölüm GitHub'dan indirilen paketler içindir. Bir Windows sertifikasıyla imzalı değiller, bu yüzden Windows onları tanımaz; [Microsoft Store](https://apps.microsoft.com/detail/9PJ9T9NL17GG?hl=tr-tr&gl=TR) sürümü imzalıdır. Ne yapılacağı ekrandaki yazıya bağlıdır:

- **"Windows kişisel bilgisayarınızı korudu"** veya tarayıcıda dosyanın "yaygın olarak indirilmediği" uyarısı: SmartScreen dosyayı değerlendirecek kadar sık görmemiştir, virüs bulmuş değildir. Dosyayı bu deponun [Releases](https://github.com/ahmtozdmr/rustremote/releases) sayfasından indirdiyseniz **Ek bilgi > Yine de çalıştır**, tarayıcıda **Sakla** seçin.
- `Trojan:...` gibi bir adla **"Tehdit bulundu"**: Defender dosyayı engellemiştir. Defender'ı kapatmayın. Adı ve sürümü bir [issue](https://github.com/ahmtozdmr/rustremote/issues) ile bildirin.

Dosyayı yayımlananla karşılaştırmak için PowerShell'de `Get-FileHash <dosya>` çalıştırın ve sonucu, GitHub'ın sürüm sayfasında dosyanın yanında gösterdiği SHA-256 değeriyle karşılaştırın.

0.3.5'ten itibaren GitHub, paketlerin bu depodaki koddan derlendiğini gösteren imzalı bir kayıt da tutar. Bir dosyayı [GitHub CLI](https://cli.github.com/) ile denetleyebilirsiniz: `gh attestation verify <dosya> --repo ahmtozdmr/rustremote`.

### Veriler nerede durur

- **Kurulu sürüm:** `%APPDATA%\org.rustremote.app\rustremote.db`
- **Microsoft Store sürümü:** `%LOCALAPPDATA%\Packages\OzdemirLabs.RustRemote_b2njq6qgeznrg\LocalState\rustremote.db`
- **Linux:** `~/.local/share/org.rustremote.app/rustremote.db`
- **Portable sürüm:** `rustremote.exe` yanındaki `data\` klasörü. Uygulama içinden güncelleme yalnızca `rustremote.exe` dosyasını değiştirir. Elle güncellerken bu klasörü yeni sürümün yanına kopyalayın.

Her birinin kasası ayrıdır. Birinden diğerine geçmek için eskisinde şifreli yedek (`.rustbackup`) alın ve yenisinde geri yükleyin.

**Microsoft Store sürümünü kaldırmak kasasını da siler**, veri klasöründeki otomatik yedekler de gider. Önce uygulamanın dışında, örneğin Belgeler altında bir yedek klasörü seçin (Ayarlar > Yedekleme).

Unutulan ana şifre geri getirilemez. Kurtarma anahtarı oluşturun (Ayarlar > Güvenlik) ve düzenli yedek alın (Ayarlar > Yedekleme).

## Kısayollar

| Kısayol | İşlev |
|---|---|
| `Ctrl+K` | Komut paleti |
| `Ctrl+Shift+Q` | Hızlı bağlan |
| `Ctrl+Shift+K` | Komut kasası |
| `Ctrl+,` | Ayarlar |
| `Ctrl+S` | Özelliklerdeki değişiklikleri kaydet |
| `Ctrl+D` | Seçili öğeyi klonla |
| `F2` | Seçili öğeyi düzenle |
| `Ctrl+Shift+W` | Etkin sekmeyi kapat |
| `Ctrl+Shift+E` | Bölünmüş ekranda diğer terminale geç |
| `Ctrl+Shift+F` | Terminalde ara |
| `Ctrl+Shift+S` | SFTP panelini aç veya kapat |
| `Ctrl+C` | Terminalde seçili metni kopyala; seçim yoksa çalışan komutu durdurur (`Ctrl+Shift+C` yalnızca kopyalar) |
| `Ctrl+V`, `Ctrl+Shift+V`, sağ tık | Terminale yapıştır |
| `Ctrl` `+` / `-` / `0`, `Ctrl`+tekerlek | Terminal yazı boyutu |
| `Esc` | En üstteki menüyü, pencereyi veya aramayı kapat (terminalde ve uzak masaüstünde sunucuya gider) |

Kısayollar ve kısa ipuçları uygulamada Ayarlar > Yardım altındadır.

## Bilinen sınırlamalar

- Gömülü RDP uzak bilgisayarın sesini çalar (yalnızca Windows'ta, host veya klasör bazında kapatılabilir), ama mikrofon, yazıcı ve sürücü yönlendirme yoktur; gerekirse `mstsc.exe` modunu kullanın.
- Gömülü RDP'de (IronRDP) sunucuda kopyalanan dosyalar orada kalır. Başka bir IronRDP sekmesine yapıştırınca doğrudan o sunucuya gider: bu bilgisayarın belleğinden geçer, diskine yazılmaz, boyut sınırı yoktur. O zamana kadar ilk sekmeyi açık tutun. Bu bilgisayara ya da Windows RDP bileşeniyle açılmış bir sekmeye yapıştırmak için önce alt çubuktaki Bu bilgisayara indir düğmesine basın; orada sınır kopya başına 4 GB'tır.
- Gömülü RDP eski TLS sürümlerini desteklemez. Windows 7 ve Server 2012 gibi eski sistemlerde uygulama bunu algılarsa Windows'ta "Gömülü Windows RDP (mstscax)" veya `mstsc.exe` ile açmayı önerir. Gömülü olan bağlanırsa uygulama o hostta hep onu kullanır.
- Windows, RDP için kendi ürettiği sertifikayı yaklaşık altı ayda bir yeniler; RustRemote o zaman bu sunucuyu yeniden sorar. Tek adresin arkasında birden çok sunucu varsa (uzak masaüstü grubu), sunucu her değiştiğinde sertifikanın değiştiği uyarısı çıkar; orada bilgisayarlarınızın güvendiği bir kurumun sertifikasını kullanın.
- Dosya Gezgini'ndeki paylaşımlar, ping, port testi ve Tracert jump sunucusundan geçmez; arkasındaki hostların çevrimiçi noktası olmaz. Windows'un kendi uzak masaüstü onun üzerinden Kerberos kullanamaz, yalnızca NTLM kullanır. Farklı jump sunucularının arkasında aynı adresi taşıyan iki host, anahtar denetiminde tek host sayılır.
- Paylaşımlarda şifreleme zorunlu tutulursa Windows Server 2008 R2 gibi eski sunucular açılamaz, Tüm Paylaşımlar da kullanılamaz.
- IP tarayıcı IPv4 ile çalışır. Ping'i engelleyen ve seçilen portlarından hiçbiri açık olmayan bir hostu göremez; adlar ancak ad sunucunuz biliyorsa çıkar.
- Ubuntu 24.04'te normal kullanıcının ping göndermesine izin verilmeyebilir. IP tarayıcı o zaman yalnızca seçilen portlardan birinde yanıt veren hostları bulur. Şu komut, bilgisayardaki tüm kullanıcılara ping izni verir: `echo 'net.ipv4.ping_group_range = 0 2147483647' | sudo tee /etc/sysctl.d/60-ping.conf && sudo sysctl --system`
- Proxmox Datacenter Manager'dan içe aktarma şimdiye kadar taklit bir sunucuyla denendi, gerçeğiyle denenmedi.
- SSH ajanındaki anahtarlar sırayla denenir. Yalnızca birkaç denemeye izin veren bir sunucu, ajanda çok anahtar varsa bağlantıyı kapatabilir; o host için anahtar dosyasını seçin.
- RSA host anahtarı 1024 bitten kısa olan çok eski switch'lere bağlanılmaz; switch üzerinde daha uzun yeni bir anahtar üretin.
- Bağlantı koparsa SFTP aktarımları sekme yeniden bağlanınca devam eder, uygulama kapatıldıktan sonra etmez. Karşılaştırma yalnızca açık iki klasöre bakar, alt klasörlere bakmaz.
- SFTP aktarımında izin ve tarih bilgisi taşınmaz; yalnızca sunucudan sunucuya kopyalanan yeni dosyalar kaynağın izinlerini alır. Okuma izni olmayan dosya `sudo` ile de açılamaz.
- Yalnızca terminaller yan yana gösterilebilir, aynı anda iki tane. Kendi penceresine yalnızca SSH sekmeleri alınabilir.
- Birden çok hostta komut, şifre soran `sudo` ile çalışmaz. Ağ cihazları çıkış kodu vermez, hatalar metinlerinden anlaşılır.
- Yapılandırma yedeği için kullanıcının yapılandırmanın tamamını okuma yetkisi olmalıdır; Cisco'da `enable` şifresi girilmez. FortiGate şifreli şifreleri her okumada farklı yazdığı için yalnızca bir şifrenin değişmesi fark olarak görünmez. Kasa yedeğine (`.rustbackup`) her cihazın yalnızca en yeni tam yapılandırması girer.
- Günlük yapılandırma yedeği uygulama kapalıyken veya kasa kilitliyken çalışmaz. Her cihazı günde bir kez okur; iki okuma arasında yapılıp geri alınan bir değişiklik görünmez. Yedeklenecek cihazların listesi ve günlük yedek anahtarı kasa yedeğine girmez.
- Arama ve denetim cihazın şu anki halini değil, son yedekteki halini görür. Cihazlar varsayılan ayarları çoğu zaman yazmaz; bu yüzden "uygun" yalnızca satırların kurala uyduğu anlamına gelir, güvenlik kanıtı değildir.
- Ağ cihazı araçları sanal cihazlarla denendi. Gerçek cihazda şimdiye kadar yalnızca yapılandırma yedeği, tek bir Huawei switch üzerinde denendi.
- Değişiklik öncesi/sonrası ve envanter Huawei, Juniper, Cisco, FortiGate ve Palo Alto yanıtlarını okur. Biçimler modele ve sürüme göre değişir: tanınmayan satır cihazın yazdığı gibi gösterilir ve satır satır karşılaştırılır. Okunanlar kasa yedeğine (`.rustbackup`) girmez.
- FortiGate'e kural sorgusu yalnızca IPv4 ile TCP ve UDP içindir, arayüz adı elle yazılır. Donanımla hızlandırdığı oturumlar paket yakalamada görünmeyebilir.

## Teknik ayrıntılar

### Kaynaktan derleme

Gereksinimler: Rust 1.94+ (MSVC araç zinciri, "Desktop development with C++" bileşeni) ve Node.js 20.19+ veya 22.12+.

```powershell
npm run setup     # bir kez: bağımlılıklar
npm run dev       # geliştirme modu
npm run build     # kurulum dosyası (setup.exe)
powershell -ExecutionPolicy Bypass -File scripts\build-portable.ps1 -SkipBuild   # portable zip
powershell -ExecutionPolicy Bypass -File scripts\build-msix.ps1 -SkipBuild       # Microsoft Store için MSIX
```

Çıktılar `target\release\bundle\` altındadır. `npm run build` her seferinde yama sürümünü bir artırır; belirli bir sürüm için `node scripts/bump-version.mjs 0.2.0` çalıştırın.

Denetimler:

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
npm --prefix ui run build
npm --prefix ui run check
npm --prefix ui test        # Node.js 22.18+
```

### Tanılama

Hatalar veri dizinindeki `logs\app.log` dosyasına yazılır (en çok 5 MB, eski iki dosya saklanır). Ayarlar > Yardım altında log klasörünü açabilir ve son satırları kopyalayabilirsiniz. Ayrıntılı günlük için uygulamayı `RUST_LOG` ile başlatın, ör. `$env:RUST_LOG="rustremote_proto_rdp=debug"; npm run dev`. Günlüğe şifre ve pano içeriği yazılmaz.

### Proje yapısı

| Yol | İçerik |
|---|---|
| `crates/core` | Ağaç, ayar devralma, protokol modelleri |
| `crates/crypto` | Argon2id, AES-256-GCM, işletim sistemi anahtarlığı |
| `crates/storage` | SQLite kasa ve `.rustbackup` biçimi |
| `crates/importer` | mRemoteNG ve CSV |
| `crates/proto-ssh` | SSH ve SFTP |
| `crates/proto-serial` | Seri portlar |
| `crates/proto-rdp` | Gömülü RDP, Windows RDP bileşeni (`mstscax`) ve `mstsc.exe` |
| `crates/proto-vnc` | VNC |
| `crates/virtualization` | Proxmox VE, Proxmox Datacenter Manager, VMware ve Nutanix envanterini okuma ve ağaçla karşılaştırma |
| `crates/team` | Ortak ekip listelerinin biçimi: imza, şifreleme, yöneticiler |
| `src-tauri` | Tauri kabuğu ve IPC komutları |
| `ui` | React ve TypeScript arayüzü |

### CSV biçimi

```csv
name,folder,protocol,host,port,username,password,icon,auto_sftp,ignore_ssl,description,tags
Firewall-01,Production/Network,web,https://192.0.2.1:8443,,admin,,firewall,,true,Firewall management page,firewall
App-01,Staging/Web,ssh,198.51.100.21,22,deploy,,linux,true,,Test application server,web|test
```

`folder` alanındaki `/` klasör düzeyidir; birden çok etiket `|` ile ayrılır. Seri portta `protocol` `serial`, `host` portun adı (`COM3`), `port` ise hızdır. `protocol` boş ya da `raw` ise port belirler (22 SSH, 3389 RDP, 443 web sayfası); diğer portlar için protokolü içe aktarma penceresinde seçersiniz. Örnek dosyayı içe aktarma ekranından kaydedebilirsiniz. Şifreli dışa aktarma için `.rustbackup` kullanın; CSV'ye yazılan şifreler düz metindir.

## İletişim

Hata ve öneriler: [issue](https://github.com/ahmtozdmr/rustremote/issues) açın ki başkaları da bulabilsin. Diğer konular için veya GitHub hesabınız yoksa: [info@rustremote.app](mailto:info@rustremote.app). Gerçek şifre, kasa dosyası veya yedek göndermeyin.

## Kod imzalama politikası

**GitHub'daki paketler bir Windows sertifikasıyla imzalı değildir.** Windows bu yüzden yayıncıyı tanımaz ve [uyarı gösterebilir](#windows-uyarı-gösterirse). [Microsoft Store](https://apps.microsoft.com/detail/9PJ9T9NL17GG?hl=tr-tr&gl=TR) sürümünü Microsoft imzalar.

GitHub'daki paketleri koruyanlar:

- **Geliştiricinin imzası.** 0.3.6 sürümünden itibaren uygulama bir güncellemeyi yalnızca bu imzayı taşıyorsa kurar. İmza anahtarı GitHub'da değildir ([nasıl çalışır](docs/releasing.md#signature-for-the-update-inside-the-app), İngilizce). Windows bu imzayı tanımaz.
- **Kaynak kaydı.** 0.3.5'ten itibaren GitHub, paketlerin bu depodan [GitHub Actions](.github/workflows/release.yml) ile derlendiğini gösteren imzalı bir kayıt tutar. [Dosya nasıl denetlenir](#windows-uyarı-gösterirse).
- **İnceleme.** Başkalarının önerdiği değişiklikleri alınmadan önce [ahmtozdmr](https://github.com/ahmtozdmr) inceler, her sürümü de elle yayımlar.

Gizlilik: [gizlilik politikası](PRIVACY.tr.md) ve [uygulamanın kendiliğinden yaptığı ağ bağlantıları](#uygulamanın-kendiliğinden-yaptığı-ağ-bağlantıları).

## Lisans

[MIT](LICENSE-MIT) veya [Apache-2.0](LICENSE-APACHE) (tercihinize göre). Kullanılan kütüphaneler ve lisansları Ayarlar > Hakkında ekranında listelenir.
