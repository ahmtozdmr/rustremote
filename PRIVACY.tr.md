# Gizlilik politikası

[English](PRIVACY.md) | Türkçe

Son güncelleme: 31 Aralık 2026

RustRemote, Windows için açık kaynaklı bir uzak bağlantı yöneticisidir. Hesap, reklam, kullanım analizi ve kendine ait bir sunucusu yoktur. **Geliştiriciye uygulamadan hiçbir veri gelmez.**

## Bilgisayarınızda kalanlar

- Oluşturduğunuz veya içe aktardığınız bağlantılar: adlar, adresler, kullanıcı adları, ayarlar ve parolalar.
- Yedeklediğiniz ağ cihazı yapılandırmaları, şifreli olarak. Bunun için ana parola gerekir.
- Envanter ve değişiklik öncesi/sonrası için ağ cihazlarından okuduklarınız ile kendi denetim kurallarınız, şifreli olarak.
- Yapılandırma şablonlarınız ve harici araçlarınız, parolalar gibi şifreli olarak.
- Oluşturduğunuz veya katıldığınız ekip listelerinin bir kopyası, şifreli olarak.
- Komutlarınız, son bağlantılar, SSH sunucu anahtarı parmak izleri ve uygulama ayarları.
- Sorun giderme için uygulama günlüğü. Sunucu adları ve adresler içerebilir, parola içermez. Uygulama bunu hiçbir yere göndermez.
- Sekmelerde açtığınız web sayfalarının çerezlerini tutan tarayıcı profilleri ve uzak masaüstü oturumlarının geçici dosyaları.
- Yalnızca siz açarsanız SSH oturum günlükleri ve yedekler.

Parolalar AES-256-GCM ile şifrelenir, anahtar ana parolanızdan türetilir. Uygulamayı ana parola olmadan kullanmayı seçerseniz anahtar uygulamanın içindedir ve parolalar, dosyayı ele geçiren birine karşı korunmaz. Ana parola varsa bağlantıların adları, adresleri ve kullanıcı adları da şifrelenir; 0.3.5 veya daha eski bir sürümün kasası siz onayladıktan sonra dönüştürülür. Ayrıntılar [güvenlik bölümündedir](README.tr.md#güvenlik).

## Uygulamanın gönderdikleri

- **Bağlandığınız sunuculara:** bağlantının gerektirdikleri, örneğin o sunucunun kullanıcı adı ve parolası.
- **Listenizdeki sunuculara:** çevrimiçi olup olmadıklarını görmek için bir TCP bağlantısı, yanıt gelmezse bir ping. Bir hosta tıkladığınızda veya kontrol istediğinizde yapılır. Ayarlar > Genel'de açarsanız ekranda görünen hostlar için kendiliğinden de yapılır.
- **Günlük yapılandırma yedeği için seçtiğiniz switch ve güvenlik duvarlarına:** kayıtlı kullanıcı adı ve parolayla bir SSH girişi ve tek bir okuma komutu, uygulama ve kasa açıkken günde bir kez. Ulaşılamayan cihaz saatte bir yeniden denenir. Siz açana kadar kapalıdır.
- **Canlı izlediğiniz sunuculara:** birkaç saniyede bir ping, yanıt gelmezse bir TCP bağlantısı. Yalnızca canlı izleme sürerken.
- **Tracert başlattığınızda:** seçtiğiniz hosta doğru ping'ler; bunları yoldaki yönlendiriciler yanıtlar. Adreslerinin adı bilgisayarınızın ad sunucusuna (DNS) sorulur.
- **Adını verdiğiniz tek bir cihaza:** seçtiğiniz klasördeki dosyalar, TFTP ile şifresiz. Yalnızca geçici dosya sunucusu açıkken.
- **Ekip listenizin bulunduğu yere,** ekip listesi kullanıyorsanız: ekibinizin seçtiği bir klasör veya SFTP sunucusu. Buradaki listede hostlar, yöneticilerin ve üyelerin adları ve yöneticiler eklerse ortak parolalar bulunur. Liste yazılmadan önce şifrelenir ve imzalanır, kendi parolalarınız içinde hiçbir zaman yer almaz. Bir yönetici bağlantı bildirimini açarsa uygulama, listenin hangi hostuna ne zaman bağlandığınızı da oraya yazar; bunun açık olduğunu uygulama size gösterir.
- **GitHub'a:** günde en fazla bir kez yeni sürüm sorgusu. GitHub, IP adresinizi ve uygulama sürümünü görür ([GitHub gizlilik bildirimi](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement)). Ayarlar > Genel'den kapatılabilir. Güncellemeyi onaylarsanız uygulama yeni sürümü GitHub'dan indirir. Microsoft Store sürümü bu istekleri yapmaz; açılışta Windows üzerinden Microsoft Store'a sorar, aynı ayar bunu da kapatır.

Arayüz, Windows'un bir parçası olan Microsoft Edge WebView2 ile çizilir; onun ayrı bir [gizlilik bildirimi](https://privacy.microsoft.com/privacystatement) vardır. Uygulamayı Microsoft Store'dan kurarsanız Microsoft kurulumla ilgili verileri aynı bildirime göre işler ve geliştiriciye kurulum sayısı ve çökme raporları gibi istatistikler gösterebilir.

## Verilerinizi silme

Tek tek bağlantıları ve parolaları uygulamada silebilirsiniz. Microsoft Store sürümünü kaldırmak, kasayla birlikte veri klasörünü de siler. Diğer sürümlerde [veri klasörünü](README.tr.md#veriler-nerede-durur) kendiniz silin. Başka yere kaydettiğiniz yedekler, günlükler ve dışa aktarımlar siz silene kadar kalır.

## Değişiklikler ve iletişim

Bu politikadaki değişiklikler bu sayfada yayımlanır, geçmişi herkese açıktır. Sorularınızı parola veya gerçek adres yazmadan bir [issue](https://github.com/ahmtozdmr/rustremote/issues) ile veya [info@rustremote.app](mailto:info@rustremote.app) adresine e-postayla iletebilirsiniz.
