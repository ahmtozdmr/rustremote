<#
.SYNOPSIS
  Microsoft Store için MSIX paketini üretir.

.DESCRIPTION
  target\release\rustremote.exe dosyasını packaging\msix içindeki bildirim ve
  simgelerle paketler: target\release\bundle\msix\RustRemote_<sürüm>_x64.msix.
  Paket imzasızdır, Partner Center'a böyle yüklenir; Store kendisi imzalar.

  Paket kimliği packaging\msix\identity.json dosyasından okunur. Değerler Partner
  Center'da, uygulamanın "Product identity" sayfasındadır.

  Store sürüm numarasının ilk bölümü 0 olamaz, bu yüzden bir artırılır:
  uygulama 0.2.4 ise paket 1.2.4.0 olur.

.PARAMETER SkipBuild
  Derlemeyi atla, mevcut target\release\rustremote.exe dosyasını kullan.

.PARAMETER Register
  .msix üretmek yerine uygulamayı bu bilgisayara deneme için kurar. İmza ve
  sertifika gerekmez, Windows'ta Geliştirici Modu açık olmalıdır. Kimlik henüz
  yoksa deneme kimliği kullanılır.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\build-msix.ps1 -SkipBuild -Register
#>
param([switch]$SkipBuild, [switch]$Register)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'   # Invoke-WebRequest is very slow with it in PS 5.1.
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

# Used only when the Windows SDK has no makeappx.exe and makepri.exe.
$sdkVersion = '10.0.26100.9457'
$sdkSha256 = '4C2E0D85F3490E7F7C065C35B4C47FE913B1BC9627E9711AE349B2CDC7EDC791'

function Read-Utf8([string]$path) { Get-Content $path -Raw -Encoding UTF8 }

function Write-Utf8([string]$path, [string]$text) {
    [IO.File]::WriteAllText($path, $text, (New-Object Text.UTF8Encoding $false))
}

# Folder with makeappx.exe and makepri.exe: Windows SDK, else Microsoft's NuGet package.
function Find-SdkTools {
    $complete = { (Test-Path (Join-Path $_ 'makeappx.exe')) -and (Test-Path (Join-Path $_ 'makepri.exe')) }
    if (${env:ProgramFiles(x86)}) {
        $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
        $found = Get-ChildItem $kits -Directory -Filter '10.*' -ErrorAction SilentlyContinue |
            Sort-Object { [version]$_.Name } -Descending |
            ForEach-Object { Join-Path $_.FullName 'x64' } |
            Where-Object $complete | Select-Object -First 1
        if ($found) { return $found }
    }
    $dir = Join-Path $root "target\msix-tools\$sdkVersion"
    $find = { Get-ChildItem (Join-Path $dir 'bin') -Directory -ErrorAction SilentlyContinue |
        ForEach-Object { Join-Path $_.FullName 'x64' } | Where-Object $complete | Select-Object -First 1 }
    $found = & $find
    if ($found) { return $found }
    Write-Host "==> Windows SDK araçları bulunamadı, nuget.org'dan indiriliyor ($sdkVersion)"
    New-Item -ItemType Directory -Path $dir -Force | Out-Null
    $zip = Join-Path $dir 'sdk.zip'
    $id = 'microsoft.windows.sdk.buildtools'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest "https://api.nuget.org/v3-flatcontainer/$id/$sdkVersion/$id.$sdkVersion.nupkg" -OutFile $zip -UseBasicParsing
    if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $sdkSha256) {
        Remove-Item $zip
        throw 'İndirilen Windows SDK araçlarının özeti tutmuyor.'
    }
    Expand-Archive $zip $dir -Force
    Remove-Item $zip
    $found = & $find
    if (-not $found) { throw "makeappx.exe bulunamadı: $dir" }
    return $found
}

$msix = Join-Path $root 'packaging\msix'
$identity = Read-Utf8 (Join-Path $msix 'identity.json') | ConvertFrom-Json
if (-not ($identity.name -and $identity.publisher -and $identity.publisherDisplayName)) {
    if (-not $Register) {
        throw 'packaging\msix\identity.json boş. Partner Center > Product identity sayfasındaki değerleri yazın veya deneme için -Register kullanın.'
    }
    $identity.name = 'RustRemote.LocalTest'
    $identity.publisher = 'CN=RustRemote Local Test'
    $identity.publisherDisplayName = 'RustRemote'
}

if (-not $SkipBuild) {
    # Every build gets a new version (patch +1); the Store refuses a repeated one.
    node scripts/bump-version.mjs
    if ($LASTEXITCODE -ne 0) { throw "Sürüm artırılamadı (çıkış kodu $LASTEXITCODE)" }
    Write-Host '==> Release derleniyor (npm run tauri build -- --no-bundle)'
    npm run tauri build -- --no-bundle
    if ($LASTEXITCODE -ne 0) { throw "Derleme başarısız (çıkış kodu $LASTEXITCODE)" }
}

$exe = Join-Path $root 'target\release\rustremote.exe'
if (-not (Test-Path $exe)) { throw "Bulunamadı: $exe (önce derleyin veya -SkipBuild olmadan çalıştırın)" }
$number = (Read-Utf8 (Join-Path $root 'src-tauri\tauri.conf.json') | ConvertFrom-Json).version
if ($number -like '*-*') { throw "$number bir beta. Microsoft Store'a yalnızca kararlı sürümler gider." }
$app = [version]$number
$version = "$($app.Major + 1).$($app.Minor).$($app.Build).0"
Write-Host "==> Uygulama $app, paket $version"

$out = Join-Path $root 'target\release\bundle\msix'
$layout = Join-Path $out 'layout'
# A test copy runs from this folder: close RustRemote if this fails.
if (Test-Path $layout) { Remove-Item $layout -Recurse -Force }
New-Item -ItemType Directory -Path $layout -Force | Out-Null
Copy-Item $exe $layout
Copy-Item (Join-Path $msix 'Assets') $layout -Recurse

$manifest = Read-Utf8 (Join-Path $msix 'AppxManifest.xml')
$values = @{
    name = $identity.name; publisher = $identity.publisher; version = $version
    displayName = $identity.displayName; publisherDisplayName = $identity.publisherDisplayName
}
foreach ($key in $values.Keys) {
    $manifest = $manifest.Replace("{{$key}}", [Security.SecurityElement]::Escape($values[$key]))
}
$manifestPath = Join-Path $layout 'AppxManifest.xml'
Write-Utf8 $manifestPath $manifest

$tools = Find-SdkTools
# resources.pri tells Windows which icon file fits which size.
$priConfig = Join-Path $out 'priconfig.xml'
& (Join-Path $tools 'makepri.exe') createconfig /cf $priConfig /dq en-US /pv 10.0.0 /o
if ($LASTEXITCODE -ne 0) { throw "makepri createconfig başarısız (çıkış kodu $LASTEXITCODE)" }
# Without this change the larger icons would be expected in packages of their own.
$config = [xml](Get-Content $priConfig -Raw)
$packaging = $config.SelectSingleNode('/resources/packaging')
if ($packaging) { [void]$packaging.ParentNode.RemoveChild($packaging) }
$config.Save($priConfig)
& (Join-Path $tools 'makepri.exe') new /pr $layout /cf $priConfig /mn $manifestPath /of (Join-Path $layout 'resources.pri') /o
if ($LASTEXITCODE -ne 0) { throw "makepri başarısız (çıkış kodu $LASTEXITCODE)" }

if ($Register) {
    Add-AppxPackage -Register $manifestPath -ForceApplicationShutdown -ForceUpdateFromAnyVersion
    Write-Host "==> Deneme kopyası kuruldu, Başlat menüsünde: $($identity.displayName)"
    Write-Host "    Kaldırmak için: Get-AppxPackage $($identity.name) | Remove-AppxPackage"
    return
}

$file = Join-Path $out "RustRemote_${version}_x64.msix"
& (Join-Path $tools 'makeappx.exe') pack /d $layout /p $file /o
if ($LASTEXITCODE -ne 0) { throw "makeappx başarısız (çıkış kodu $LASTEXITCODE)" }
Write-Host "==> Partner Center'a yüklenecek paket: $file"
