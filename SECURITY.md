# Security policy

[Türkçe](#türkçe)

## Reporting a weakness

Please report it privately, not in a public issue or pull request:

**[Report a vulnerability](https://github.com/ahmtozdmr/rustremote/security/advisories/new)** (a GitHub account is needed; the same form is under **Security and quality > Report a vulnerability**)

**No GitHub account, or the form does not open?** Write to [info@rustremote.app](mailto:info@rustremote.app). Email is not end-to-end encrypted, so the form is the better way if you can use it.

Only the maintainer and you can read the report in the form. The conversation about it, and a fix if you want to propose one, stay there until a fixed version is out.

What helps:

- the version (**Settings > About**), the kind of copy (Microsoft Store, `setup.exe`, portable, Ubuntu) and the version of the system,
- what somebody could do with it and what they need for it, for example a copy of the vault file or a server under their control,
- the steps, or the place in the code.

Never send real passwords, addresses, vault files or backups. Make up an example instead.

Please wait with publishing the details until a fixed version is out. You are named in the release text if you like.

## Which versions get fixes

Only the newest one. A fix is a new version on the [Releases](https://github.com/ahmtozdmr/rustremote/releases) page and in the [Microsoft Store](https://apps.microsoft.com/detail/9PJ9T9NL17GG).

## What counts

Of most interest: ways to read the vault or a password in it, passwords or keys left on the disk, on a command line or in a log, connections to a wrong server that go unnoticed, and data from a server, a device or an imported file that makes the app do something it should not.

Known limits are not reports; they are listed under [Security in the README](README.md#security), for example what malware in your Windows account can do while the vault is open.

A hole in a library belongs to that library's project first; the ones that matter most are listed under [What it is built on](README.md#what-it-is-built-on). Tell us too if RustRemote is affected by it.

## Automatic checks

Libraries, code and history are checked on GitHub, see [docs/security-checks.md](docs/security-checks.md). There has been no independent security audit so far.

## Türkçe

Bulduğunuz güvenlik açığını herkese açık bir issue veya pull request olarak değil, **[özel bildirim formuyla](https://github.com/ahmtozdmr/rustremote/security/advisories/new)** iletin (GitHub hesabı gerekir). Formdaki bildirimi yalnızca siz ve projenin sahibi görür.

**GitHub hesabınız yoksa veya form açılmazsa** [info@rustremote.app](mailto:info@rustremote.app) adresine yazın. E-posta uçtan uca şifreli değildir; kullanabiliyorsanız formu tercih edin.

Sürümü (**Ayarlar > Hakkında**), açığın neye yol açtığını ve adımlarını yazın. Gerçek şifre, adres, kasa dosyası veya yedek göndermeyin. Ayrıntıları düzeltilmiş sürüm çıkana kadar yayımlamayın. Düzeltmeler yalnızca en yeni sürüme yapılır. Bilinen sınırlar [README'nin Güvenlik bölümündedir](README.tr.md#güvenlik).
