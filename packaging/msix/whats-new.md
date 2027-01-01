# "What's new in this version" on the Microsoft Store

Newest version first. Each language is a heading with the language code of the
Store listing; the text of one language is at most 1500 characters. It is shown
as plain text, so no links or bold.

## 0.3.7-beta.4

### en-us

To go back to 0.3.6 later, use the vault copy that the app makes at the first start. If you keep the current vault, first turn off the new SSH setting.

Team lists: use the new SSH setting in a list only when the whole team has this version. 0.3.6 cannot read such a list and goes on with the last one it could read.

- Dropping a single file onto the SFTP panel works again.
- Services and logs of a Linux server in a window, over SSH. Right-click an SSH host > Tools (advanced mode). Needs systemd on the server.
- The Windows services window shows only installed services; system services on request.
- Started and stopped services are recorded in services.log.

### tr-tr

Sonradan 0.3.6'ya dönmek için uygulamanın ilk açılışta aldığı kasa kopyasını kullanın. Şimdiki kasayla dönecekseniz önce yeni SSH ayarını kapatın.

Ekip listeleri: Yeni SSH ayarını bir listede ancak tüm ekip bu sürüme geçtiyse kullanın. 0.3.6 böyle bir listeyi okuyamaz, okuyabildiği son listeyle çalışmaya devam eder.

- SFTP paneline tek dosya sürükleyip bırakmak yeniden çalışıyor.
- Linux sunucusunun servisleri ve logları tek pencerede, SSH üzerinden. SSH hostuna sağ tık > Araçlar (Gelişmiş görünüm). Sunucuda systemd gerekir.
- Windows servisleri penceresi yalnızca sonradan kurulan servisleri gösterir, sistem servisleri istenince görünür.
- Başlatılan ve durdurulan servisler services.log dosyasına yazılır.

## 0.3.7-beta.3

### en-us

To go back to 0.3.6 later, use the vault copy that the app makes at the first start. If you keep the current vault, first turn off the new SSH setting.

Team lists: use the new SSH setting in a list only when the whole team has this version. 0.3.6 cannot read such a list and goes on with the last one it could read.

- Only up-to-date SSH algorithms: a setting under Settings > Security (advanced mode) refuses devices that offer only outdated algorithms. Hosts and folders can be exceptions. Off by default.
- Services and event log of a Windows server in a window, without a remote desktop. Right-click a Windows host > Tools (advanced mode). Needs port 445 or 135 and an administrator of the server.
- The status bar shows which network adapter leads to the host: cable, Wi-Fi, mobile data or VPN.
- The first screen says what a vault without a master password means.
- Contact address: info@rustremote.app, also under Settings > About.
- The Ubuntu version is no longer a beta.

### tr-tr

Sonradan 0.3.6'ya dönmek için uygulamanın ilk açılışta aldığı kasa kopyasını kullanın. Şimdiki kasayla dönecekseniz önce yeni SSH ayarını kapatın.

Ekip listeleri: Yeni SSH ayarını bir listede ancak tüm ekip bu sürüme geçtiyse kullanın. 0.3.6 böyle bir listeyi okuyamaz, okuyabildiği son listeyle çalışmaya devam eder.

- SSH'de yalnızca güncel algoritmalar: Ayarlar > Güvenlik altındaki bu ayar (Gelişmiş görünüm), yalnızca eski algoritma sunan cihazları reddeder. Host ve klasörlere istisna tanınabilir. Varsayılanı kapalıdır.
- Windows sunucusunun servisleri ve olay günlüğü, uzak masaüstü açmadan tek pencerede. Windows hostuna sağ tık > Araçlar (Gelişmiş görünüm). Port 445 veya 135 ile sunucuda yönetici bir hesap gerekir.
- Durum çubuğu hosta hangi ağ adaptöründen gidildiğini gösterir: kablo, Wi-Fi, mobil veri veya VPN.
- İlk açılış ekranı, ana şifresiz kasanın ne anlama geldiğini söyler.
- İletişim adresi: info@rustremote.app, Ayarlar > Hakkında bölümünde de var.
- Ubuntu sürümü artık beta değil.

## 0.3.6

### en-us

Before you update: 0.3.5 and older cannot open a vault with an encrypted host list. The app asks before it encrypts yours; save a backup first. If several computers use the same vault file, update all of them first.

- The host list is encrypted with your master password: names, addresses, user names and known server keys can no longer be read from the vault file.
- Locking keeps your sessions: SSH, RDP and the others go on behind the lock screen. A setting closes them as before.
- Deleted hosts and folders can be restored for 30 days: Undo in the bar at the top, or main menu > Recently deleted.
- SFTP queue: pause, retry and limit transfers. After a lost connection they continue where they stopped once the tab is connected again. Also new: folder bookmarks, permissions and owner, comparing two folders.
- Jump server: SSH, RDP, VNC and web hosts open through another SSH server. Choose it in the properties of a host or folder.
- SSH port forwarding: open a web page or database that only an SSH server can reach. Right-click a host > Tools > Forward a port.
- Docker: the containers of an SSH host in a window, with log, shell and restart. Right-click a host > Tools > Docker.
- VNC: copy and paste text in both directions. Can be turned off.

### tr-tr

Güncellemeden önce: 0.3.5 ve öncesi, host listesi şifreli bir kasayı açamaz. Uygulama sizinkini şifrelemeden önce sorar; önce yedek alın. Aynı kasa dosyasını birden çok bilgisayar kullanıyorsa önce hepsini güncelleyin.

Geliştirici imzası, bundan sonraki sürümden itibaren denetlenir. GitHub'dan indirilen paketi şimdiden denetlemek için: gh attestation verify DOSYA --repo ahmtozdmr/rustremote

- Host listesi ana şifrenizle şifrelenir: adlar, adresler, kullanıcı adları ve tanınan sunucu anahtarları artık kasa dosyasından okunamaz.
- Kilitlemek oturumları kapatmaz: SSH, RDP ve diğerleri kilit ekranının arkasında sürer. İstenirse ayarlardan eskisi gibi kapanır.
- Silinen host ve klasörler 30 gün boyunca geri alınabilir: üstteki çubukta Geri al veya ana menü > Silinenler.
- SFTP kuyruğu: aktarımlar duraklatılır, yeniden denenir, hızı sınırlanır. Bağlantı koparsa sekme yeniden bağlanınca kaldığı yerden devam eder. Ayrıca klasör yer imleri, izinler ve sahip, iki klasörü karşılaştırma.
- Jump sunucusu: SSH, RDP, VNC ve web hostları başka bir SSH sunucusu üzerinden açılır. Host veya klasör özelliklerinden seçilir.
- SSH port yönlendirme: yalnızca bir SSH sunucusunun ulaştığı web sayfasını veya veritabanını açar. Hosta sağ tık > Araçlar > Port yönlendir.
- Docker: SSH hostundaki container'lar tek pencerede; log, kabuk ve yeniden başlatma. Hosta sağ tık > Araçlar > Docker.
- VNC: metin iki yönde kopyalanıp yapıştırılır. Kapatılabilir.

## 0.3.5

### en-us

This version puts security first:
- The vault notices when its file was changed without the master password. It stays locked, shows the changes and asks before it opens.
- The default password goes only with the default user name.
- Copied passwords reach an IronRDP server only with Ctrl+V, and the clipboard shared with RDP servers can be turned off. Locking the vault also clears a copied password.
- A recovery key works only once. Restoring a backup asks before it adds external programs or loosens security settings.

Before you update: save a backup. If you have a recovery key and have changed the master password since you made it, renew the key (Settings > Security).

Also new:
- German, Spanish and French (beta). Settings > General > Language.
- Duplicate hosts: Main menu > Tools lists entries with the same address, protocol and port side by side. Nothing is deleted by itself.
- Password generator in the Tools panel and in Ctrl+K. Nothing it makes is saved.
- A failed RDP connection says in a few words what happened and what to try.
- Team lists are hidden until you switch them on or have one.
- Fixed: an open VNC tab kept one processor core busy.

### tr-tr

Bu sürümde güvenlik önde:
- Kasa, dosyası ana şifre bilinmeden değiştirildiyse bunu fark eder. Kilitli kalır, değişiklikleri gösterir ve açmadan önce sorar.
- Varsayılan şifre yalnızca varsayılan kullanıcı adıyla gönderilir.
- Kopyalanan şifreler IronRDP sunucusuna yalnızca Ctrl+V ile gider, RDP sunucularıyla ortak pano kapatılabilir. Kasayı kilitlemek kopyalanan şifreyi de siler.
- Kurtarma anahtarı yalnızca bir kez kullanılır. Yedek geri yüklenirken harici programlar eklenmeden veya güvenlik ayarları gevşetilmeden önce sorulur.

Güncellemeden önce yedek alın. Kurtarma anahtarınız varsa ve onu oluşturduktan sonra ana şifreyi değiştirdiyseniz anahtarı yenileyin (Ayarlar > Güvenlik).

Diğer yenilikler:
- Almanca, İspanyolca ve Fransızca (beta). Ayarlar > Genel > Dil.
- Yinelenen hostlar: ana menü > Araçlar altında adresi, protokolü ve portu aynı olan kayıtlar yan yana listelenir. Kendiliğinden hiçbir şey silinmez.
- Araçlar panelinde ve Ctrl+K'de şifre üreteci. Ürettiği şifreler hiçbir yere kaydedilmez.
- Kurulamayan RDP bağlantısı ne olduğunu ve ne deneyebileceğinizi kısaca yazar.
- Ekip listeleri, siz açana veya bir listeniz olana kadar gizlidir.
- Düzeltildi: açık bir VNC sekmesi bir işlemci çekirdeğini sürekli meşgul ediyordu.

## 0.3.4

### en-us

- New: IP scanner. Scan one subnet such as 192.168.1.x (at most 256 addresses at a time), see which hosts answer with their name and open ports, and add the ones you pick to a folder. Open it with + above the list. Scan only networks you are allowed to scan.
- New: import from Proxmox Datacenter Manager. Choose Proxmox and add port 8443 to the address. All its clusters are shown in one list, each in a folder of its own. Addresses from the guest agent are read from each cluster with a read-only login of its own.
- Machines can be given another name while they are imported; a later import keeps it.
- The port test names the usual service of an open port.
- The key of an open vault is kept in memory that Windows does not write to its page file.

### tr-tr

- Yeni: IP tarayıcı. 192.168.1.x gibi tek bir subneti tarar (bir seferde en çok 256 adres), yanıt veren hostları adları ve açık portlarıyla gösterir, seçtiklerinizi bir klasöre ekler. Listenin üstündeki + düğmesinden açılır. Yalnızca taramaya yetkili olduğunuz ağları tarayın.
- Yeni: Proxmox Datacenter Manager'dan içe aktarma. Proxmox'u seçin ve adrese 8443 portunu ekleyin. Yönettiği bütün cluster'lar tek listede çıkar, her biri kendi klasörüne girer. Misafir ajanının bildirdiği adresler, her cluster'ın kendi salt okunur girişiyle okunur.
- İçe aktarırken makinelere başka bir ad verilebilir; sonraki okumalar bu adı korur.
- Port testi, açık portta genellikle hangi servisin çalıştığını yazar.
- Açık kasanın anahtarı, Windows'un sayfa dosyasına yazmadığı bir bellek alanında durur.

## 0.3.3

### en-us

- Please note: RustRemote now asks before it trusts a new SSH server or an RDP certificate this computer cannot verify. Most Windows servers use a certificate they made themselves, so expect the question once for each of them. Settings > Security turns either question off.
- New: copy files between the Windows shares of two connected servers in a window with two panes. Nothing is saved on this computer.
- New: Settings > Shares (SMB) can switch Windows shares off or require encryption. The shares of a host can be used only after you connect to it.
- RDP with mstsc.exe: the password no longer appears for a moment on a command line, where other programs on the PC could read it.
- Importing virtual machines (vCenter, ESXi, Nutanix, Proxmox VE) is easier to find, for example under + above the list.
- The port test accepts ranges such as 8000-8010.
- Fixed: an open web tab turned black under menus and searches.

### tr-tr

- Lütfen dikkat: RustRemote artık yeni bir SSH sunucusuna veya bu bilgisayarın doğrulayamadığı bir RDP sertifikasına güvenmeden önce soruyor. Çoğu Windows sunucusu kendi ürettiği sertifikayı kullanır, bu yüzden her biri için bir kez soru gelir. İki soru da Ayarlar > Güvenlik altından kapatılabilir.
- Yeni: Bağlı iki sunucunun Windows paylaşımları arasında, iki bölmeli bir pencerede dosya kopyalama. Bu bilgisayara hiçbir şey kaydedilmez.
- Yeni: Ayarlar > Paylaşımlar (SMB) altında Windows paylaşımları kapatılabilir veya şifreleme zorunlu tutulabilir. Bir hostun paylaşımları ancak hosta bağlandıktan sonra kullanılır.
- mstsc.exe ile RDP: Parola artık kısa süreliğine bir komut satırında görünmüyor; bilgisayardaki başka programlar onu orada okuyabiliyordu.
- Sanal makine aktarma (vCenter, ESXi, Nutanix, Proxmox VE) daha kolay bulunuyor, örneğin listenin üstündeki + altında.
- Port testi 8000-8010 gibi aralıkları kabul ediyor.
- Düzeltildi: Açık web sekmesi menü veya arama açılınca siyaha dönüyordu.

## 0.3.2

### en-us

- Fixed: RustRemote could close by itself while an embedded RDP tab (IronRDP) was open, more likely with several of them. If you use embedded RDP, please update.
- Fixed: Embedded Windows RDP could not be opened while a web tab was open.
- Windows Hello: the settings now say beforehand that Windows asks more than once and that every question has to be confirmed.
- Fixed: a mouse pointer resting over the search results could choose another host, so that Enter opened the wrong one.
- Choosing a host in the search box goes straight to it, the list on the left no longer slides past.
- Quick connect has separate fields for the host and the user name, for example for name@company.local. It is now at the top of the tools panel.

### tr-tr

- Düzeltildi: Uygulama içi RDP sekmesi (IronRDP) açıkken RustRemote kendiliğinden kapanabiliyordu, birden çok sekmede daha sık. Uygulama içi RDP kullanıyorsanız lütfen güncelleyin.
- Düzeltildi: Bir web sekmesi açıkken Gömülü Windows RDP açılamıyordu.
- Windows Hello: Ayarlar artık Windows'un birden çok kez soracağını ve her soruyu onaylamak gerektiğini önceden söylüyor.
- Düzeltildi: Arama sonuçlarının üzerinde duran fare işaretçisi başka bir hostu seçebiliyordu, Enter yanlış hostu açıyordu.
- Arama kutusunda seçilen hosta doğrudan gidiliyor, soldaki liste artık baştan sona kaymıyor.
- Hızlı bağlan'da sunucu ve kullanıcı adı için ayrı alanlar var, örneğin ad@firma.local için. Artık Araçlar panelinin en üstünde.

## 0.3.1

### en-us

- Open the vault with Windows Hello: face, fingerprint or PIN. Off by default, Settings > Security.
- Configuration backup of switches and firewalls with a list of devices, once a day by itself if you like.
- Import virtual machines from VMware and Nutanix, and RAW hosts from mRemoteNG.
- Tracert inside the app, and a pause button in the ping window.
- Command vault: a copy button on every command and 50 commands for Windows Server.
- Embedded RDP (IronRDP): copied files go from one RDP tab straight to another. They are downloaded to this PC only when you ask for it.
- Session logs in a folder per device, with a size limit for automatic logs.
- Basic and Advanced mode: new installations start with short menus. If you update, everything stays as it is.
- Signing out of a remote desktop closes its tab.
- Windows inside the app can be moved.
- Backups now hold the app settings too. You choose whether to restore them.
- Team lists: a spare key for the administrator.

The online status of hosts is no longer checked automatically. Settings > General switches it on again.

Save a backup before you update (Settings > Backup).

### tr-tr

- Kasa Windows Hello ile açılabilir: yüz, parmak izi veya PIN. Varsayılan olarak kapalıdır, Ayarlar > Güvenlik.
- Switch ve firewall'ların yapılandırma yedeği için cihaz listesi; isterseniz her gün kendiliğinden alınır.
- VMware ve Nutanix'ten sanal makineleri, mRemoteNG'den RAW hostları içe aktarma.
- Uygulama içinde Tracert ve ping penceresinde duraklatma düğmesi.
- Komut kasası: her komutta kopyalama düğmesi ve Windows Server için 50 komut.
- Gömülü RDP (IronRDP): kopyalanan dosyalar bir RDP sekmesinden diğerine doğrudan gider. Bu bilgisayara yalnızca siz isteyince indirilir.
- Oturum kayıtları cihaz başına ayrı klasörde, otomatik kayıtlarda boyut sınırı var.
- Basit ve Gelişmiş mod: yeni kurulumlar kısa menülerle açılır. Güncelleyenlerde her şey olduğu gibi kalır.
- Uzak masaüstünde oturumu kapatınca sekmesi de kapanır.
- Uygulama içindeki pencereler taşınabilir.
- Yedekler artık uygulama ayarlarını da içerir. Geri yükleyip yüklememeyi siz seçersiniz.
- Ekip listeleri: yönetici için yedek anahtar.

Hostların çevrimiçi durumu artık kendiliğinden kontrol edilmez. Ayarlar > Genel bölümünden açabilirsiniz.

Güncellemeden önce yedek alın (Ayarlar > Yedekleme).

## 0.3.0

### en-us

- Five looks to choose from in Settings, four of them with a start page.
- Two SSH terminals side by side, and SSH tabs in their own window for a second monitor.
- Tags, smart folders, named workspaces and shorter right-click menus.
- Serial ports for console cables, login with an SSH agent, sound in the built-in RDP client.
- SFTP: download folders, copy from server to server, save with sudo.
- Import from Proxmox, and management pages such as iDRAC or FortiGate in a tab.
- Run a command on several hosts and compare the results in a table.
- For network devices: configuration backup with differences, check before and after a change, inventory, "where is this device plugged in?", firewall rule lookup and safe pasting. Shown only for switches and firewalls.
- Ping window: add and remove hosts, set the packet size, see outages.
- 584 ready-made commands for 34 device types.
- Team lists: share hosts with colleagues, encrypted.
- Updates from the Store can be installed from inside the app from the next version on.

Save a backup before you update (Settings > Backup). Try the tools for network devices on a test device first.

### tr-tr

- Ayarlar'dan seçilen beş görünüm; dördünde başlangıç sayfası var.
- Yan yana iki SSH terminali ve ikinci monitör için ayrı pencereye alınan SSH sekmesi.
- Etiketler, akıllı klasörler, adlandırılmış çalışma alanları ve daha kısa sağ tık menüleri.
- Konsol kablosu için seri port, SSH ajanı ile giriş, gömülü RDP'de ses.
- SFTP: klasör indirme, sunucudan sunucuya kopyalama, sudo ile kaydetme.
- Proxmox'tan içe aktarma; iDRAC veya FortiGate gibi yönetim sayfaları sekmede.
- Bir komutu birden çok hostta çalıştırıp sonuçları tabloda karşılaştırma.
- Ağ cihazları için: farkları gösteren yapılandırma yedeği, değişiklik öncesi ve sonrası denetimi, envanter, "Nereye takılı?", firewall kural sorgusu ve güvenli yapıştırma. Yalnızca switch ve firewall'larda görünür.
- Ping penceresi: host ekleyip çıkarma, paket boyutu, kesintilerin kaydı.
- 34 cihaz türü için 584 hazır komut.
- Ekip listeleri: hostları iş arkadaşlarınızla şifreli olarak paylaşın.
- Store güncellemeleri bir sonraki sürümden itibaren uygulamanın içinden kurulabilir.

Güncellemeden önce yedek alın (Ayarlar > Yedekleme). Ağ cihazı araçlarını önce bir test cihazında deneyin.

## 0.2.5

### en-us

- Edit text and configuration files right in the SFTP panel.
- Upload whole folders with their subfolders by dragging them in.
- Give folders and hosts a colour, and sort tabs by dragging them.
- Faster and more reliable online check. The dots also show why a host is not reachable.
- When the default password changes, hosts that store the old one themselves can be updated too.
- Export a single folder.
- An Embedded Windows RDP tab no longer turns black while a menu is open.
- SSH and database libraries updated for security. Very old devices with an RSA key shorter than 1024 bits are now refused.

### tr-tr

- SFTP panelinde metin ve ayar dosyalarını doğrudan düzenleyin.
- Klasörleri alt klasörleriyle birlikte sürükleyerek yükleyin.
- Klasör ve hostlara renk verin, sekmeleri sürükleyerek sıralayın.
- Çevrimiçi denetimi daha hızlı ve güvenilir. Noktalar hosta neden ulaşılamadığını da gösterir.
- Varsayılan parola değişince onu kendi üzerinde saklayan hostlar da güncellenebilir.
- Tek bir klasörü dışa aktarın.
- Menü açıkken gömülü Windows RDP sekmesi artık kararmıyor.
- SSH ve veritabanı kütüphaneleri güvenlik için güncellendi. RSA anahtarı 1024 bitten kısa olan çok eski cihazlara artık bağlanılmaz.
