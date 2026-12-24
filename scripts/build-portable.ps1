<#
.SYNOPSIS
  RustRemote taşınabilir (portable) paketini üretir.

.DESCRIPTION
  Release rustremote.exe derler (kurulum paketi olmadan), diğer kurulum paketlerinin
  yanına target\release\bundle\portable\RustRemote-Portable-<sürüm>\ klasörüne kopyalar,
  portable.flag + boş data\ + README.txt ekler ve aynı yerde
  RustRemote-Portable-<sürüm>-x64.zip olarak sıkıştırır. Bitince zip'in tam yolunu yazar.

.PARAMETER SkipBuild
  Derlemeyi atla, mevcut target\release\rustremote.exe dosyasını kullan.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\build-portable.ps1
#>
param([switch]$SkipBuild)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not $SkipBuild) {
    # Every build gets a new version (patch +1), so files never collide.
    node scripts/bump-version.mjs
    if ($LASTEXITCODE -ne 0) { throw "Sürüm artırılamadı (çıkış kodu $LASTEXITCODE)" }
    Write-Host '==> Release derleniyor (npm run tauri build -- --no-bundle)'
    npm run tauri build -- --no-bundle
    if ($LASTEXITCODE -ne 0) { throw "Derleme başarısız (çıkış kodu $LASTEXITCODE)" }
}

$exe = Join-Path $root 'target\release\rustremote.exe'
if (-not (Test-Path $exe)) { throw "Bulunamadı: $exe (önce derleyin veya -SkipBuild olmadan çalıştırın)" }

# Next to the installer (target\release\bundle\nsis).
$ver = (Get-Content (Join-Path $root 'src-tauri\tauri.conf.json') -Raw -Encoding UTF8 | ConvertFrom-Json).version
$out = Join-Path $root 'target\release\bundle\portable'
$pkg = Join-Path $out "RustRemote-Portable-$ver"
$zip = Join-Path $out "RustRemote-Portable-$ver-x64.zip"
Write-Host "==> Sürüm: $ver"

New-Item -ItemType Directory -Path $out -Force | Out-Null
if (Test-Path $pkg) { Remove-Item $pkg -Recurse -Force }
New-Item -ItemType Directory -Path (Join-Path $pkg 'data') -Force | Out-Null

Copy-Item $exe (Join-Path $pkg 'rustremote.exe')
Set-Content -Path (Join-Path $pkg 'portable.flag') -Value 'RustRemote portable mode' -Encoding UTF8
# Compress-Archive skips empty folders, so keep a placeholder in data\.
Set-Content -Path (Join-Path $pkg 'data\.keep') -Value '' -Encoding UTF8

$readme = @'
RustRemote - Taşınabilir (Portable) Sürüm
=======================================

Kurulum gerekmez: rustremote.exe dosyasını çalıştırın.

- portable.flag dosyası bu klasörde durdukça RustRemote taşınabilir modda çalışır.
- Kasa (rustremote.db), yedekler (rustremote.db.bak), WebView2 profilleri ve
  günlükler %APPDATA% yerine bu klasördeki data\ altında tutulur.
- Klasörü USB belleğe veya başka bir bilgisayara olduğu gibi taşıyabilirsiniz.
- Yeni sürüm çıkınca durum çubuğunda görünür; uygulama onayınızla kendini günceller.
- Elle geçerken eski klasördeki data\ klasörünü buraya kopyalayın.
- Klasör yazılabilir olmalıdır; değilse RustRemote standart konuma (%APPDATA%) döner.
- Microsoft Edge WebView2 Runtime gerekir (Windows 10/11'de genellikle yüklüdür).
- Çalışma modu ve veri dizini: Ayarlar > Genel sayfasının altında görünür.

Kasa dosyası ana şifrenizle şifrelidir; yine de data\ klasörünü güvenli tutun.
'@
Set-Content -Path (Join-Path $pkg 'README.txt') -Value $readme -Encoding UTF8

if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path $pkg -DestinationPath $zip
$zipPath = (Resolve-Path $zip).Path
Write-Host "==> Portable klasör: $((Resolve-Path $pkg).Path)"
Write-Host "==> Hazır (zip): $zipPath"
