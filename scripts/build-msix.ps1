<#
.SYNOPSIS
    Packs the built Shotcove release exe into a .msix. Run `cargo build --release` first.

.PARAMETER Arch
    "x64" (default) or "arm64". arm64 needs a build made with --target aarch64-pc-windows-msvc.

.PARAMETER Sign
    Sign with a local self-signed test certificate, created on first use.

.PARAMETER Install
    Install the package after packing (needs -Sign).

.EXAMPLE
    .\scripts\build-msix.ps1 -Sign -Install
#>
param(
    [ValidateSet("x64", "arm64")]
    [string]$Arch = "x64",
    [switch]$Sign,
    [switch]$Install
)

$ErrorActionPreference = "Stop"

$RepoRoot = Split-Path -Parent $PSScriptRoot
$TargetDir = Join-Path $RepoRoot "target"
$MsixDir = Join-Path $RepoRoot "scripts\msix"
$CertDir = Join-Path $MsixDir ".cert"
$StagingDir = Join-Path $TargetDir "msix-staging"
$OutDir = Join-Path $TargetDir "msix-out"

$ArchMsix = @{ x64 = "x64"; arm64 = "arm64" }
$RustTarget = @{ x64 = "x86_64-pc-windows-msvc"; arm64 = "aarch64-pc-windows-msvc" }

# The publisher id part of a PackageFamilyName, computed as Windows does.
function Get-PublisherId([string]$Publisher) {
    $bytes = [System.Text.Encoding]::Unicode.GetBytes($Publisher)
    $hash = [System.Security.Cryptography.SHA256]::Create().ComputeHash($bytes)
    $alphabet = "0123456789abcdefghjkmnpqrstvwxyz"
    $bits = ($hash[0..7] | ForEach-Object { [Convert]::ToString($_, 2).PadLeft(8, '0') }) -join ''
    $bits += '0'
    $result = ""
    for ($i = 0; $i -lt 13; $i++) {
        $index = [Convert]::ToInt32($bits.Substring($i * 5, 5), 2)
        $result += $alphabet[$index]
    }
    return $result
}

function Find-SdkTool([string]$Name) {
    $cmd = Get-Command $Name -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $found = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin" -Recurse -Filter $Name -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -match "\\x64\\" } |
        Sort-Object FullName -Descending | Select-Object -First 1
    if (-not $found) { throw "$Name not found. Install the Windows SDK (it ships with Visual Studio's 'Desktop development with C++' workload)." }
    return $found.FullName
}

$Version = (Select-String -Path (Join-Path $RepoRoot "Cargo.toml") -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$MsixVersion = "$Version.0"

Write-Host "==> Shotcove v$Version ($Arch)" -ForegroundColor Cyan

# Cross builds land in target\<triple>\release, host builds in target\release.
$ExeSrc = Join-Path $TargetDir "$($RustTarget[$Arch])\release\shotcove.exe"
if (-not (Test-Path $ExeSrc)) {
    $HostExeSrc = Join-Path $TargetDir "release\shotcove.exe"
    if ($Arch -eq "x64" -and (Test-Path $HostExeSrc)) {
        $ExeSrc = $HostExeSrc
    } else {
        throw "Build output not found at $ExeSrc. Build it first: cargo build --release --target $($RustTarget[$Arch])."
    }
}

Write-Host "==> Staging payload" -ForegroundColor Cyan
if (Test-Path $StagingDir) { Remove-Item $StagingDir -Recurse -Force }
# The Store package keeps the exe where the NSIS installer puts it.
$VfsExeDir = Join-Path $StagingDir "VFS\Local AppData\Shotcove"
New-Item -ItemType Directory -Path $VfsExeDir -Force | Out-Null
New-Item -ItemType Directory -Path (Join-Path $StagingDir "Assets") | Out-Null

Copy-Item $ExeSrc (Join-Path $VfsExeDir "shotcove.exe")

$AssetsSrcDir = Join-Path $MsixDir "Assets"
Get-ChildItem $AssetsSrcDir -Filter "*.png" | ForEach-Object {
    Copy-Item $_.FullName (Join-Path $StagingDir "Assets\$($_.Name)")
}

$Template = Get-Content (Join-Path $MsixDir "AppxManifest.template.xml") -Raw
$Manifest = $Template -replace '\{\{VERSION\}\}', $MsixVersion -replace '\{\{ARCH\}\}', $ArchMsix[$Arch]
Set-Content -Path (Join-Path $StagingDir "AppxManifest.xml") -Value $Manifest -Encoding UTF8

# Resources.pri lets Windows pick the asset matching the DPI.
Write-Host "==> Indexing resources (makepri)" -ForegroundColor Cyan
$makepri = Find-SdkTool "makepri.exe"
& $makepri new /pr $StagingDir /cf (Join-Path $MsixDir "priconfig.xml") /of (Join-Path $StagingDir "Resources.pri") /o | Out-Null
if ($LASTEXITCODE -ne 0) { throw "makepri failed with exit code $LASTEXITCODE" }

New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$ManifestXml = [xml]$Manifest
$IdentityName = $ManifestXml.Package.Identity.Name
$Publisher = $ManifestXml.Package.Identity.Publisher
$PublisherId = Get-PublisherId $Publisher
$MsixName = "${IdentityName}_${MsixVersion}_$($ArchMsix[$Arch])__${PublisherId}.msix"
$MsixPath = Join-Path $OutDir $MsixName

Write-Host "==> Packing $MsixName" -ForegroundColor Cyan
$makeappx = Find-SdkTool "makeappx.exe"
& $makeappx pack /d $StagingDir /p $MsixPath /overwrite
if ($LASTEXITCODE -ne 0) { throw "makeappx failed with exit code $LASTEXITCODE" }

if ($Sign) {
    New-Item -ItemType Directory -Path $CertDir -Force | Out-Null
    $PfxPath = Join-Path $CertDir "shotcove-test.pfx"
    $CerPath = Join-Path $CertDir "shotcove-test.cer"
    $CertSubject = "CN=AB590003-9108-4489-A869-366AA4C19104"
    $PfxPassword = "shotcove"

    if (-not (Test-Path $PfxPath)) {
        Write-Host "==> Creating local test certificate ($CertSubject)" -ForegroundColor Cyan
        $cert = New-SelfSignedCertificate -Type Custom -Subject $CertSubject -KeyUsage DigitalSignature `
            -FriendlyName "Shotcove MSIX Test Cert" -CertStoreLocation "Cert:\CurrentUser\My" `
            -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}false")
        $securePwd = ConvertTo-SecureString -String $PfxPassword -Force -AsPlainText
        Export-PfxCertificate -Cert $cert -FilePath $PfxPath -Password $securePwd | Out-Null
        Export-Certificate -Cert $cert -FilePath $CerPath | Out-Null
    }

    # A self-signed certificate must be in both Trusted Root and Trusted People.
    $alreadyTrusted = Get-ChildItem "Cert:\LocalMachine\Root" -ErrorAction SilentlyContinue |
        Where-Object { $_.Subject -eq $CertSubject }
    if (-not $alreadyTrusted) {
        Write-Host "==> Trusting certificate for local installs (admin required)" -ForegroundColor Yellow
        try {
            Import-Certificate -FilePath $CerPath -CertStoreLocation "Cert:\LocalMachine\Root" -ErrorAction Stop | Out-Null
            Import-Certificate -FilePath $CerPath -CertStoreLocation "Cert:\LocalMachine\TrustedPeople" -ErrorAction Stop | Out-Null
        } catch {
            Write-Host "    Not running as admin - requesting elevation for this one step (UAC prompt)..." -ForegroundColor Yellow
            $importCmd = "Import-Certificate -FilePath '$CerPath' -CertStoreLocation 'Cert:\LocalMachine\Root'; Import-Certificate -FilePath '$CerPath' -CertStoreLocation 'Cert:\LocalMachine\TrustedPeople'"
            $proc = Start-Process powershell -ArgumentList "-NoProfile", "-Command", $importCmd -Verb RunAs -Wait -PassThru
            if ($proc.ExitCode -ne 0) {
                Write-Host "    Elevation failed or was declined. Manually import $CerPath into 'Trusted Root Certification Authorities' and 'Trusted People' to install locally." -ForegroundColor Red
            }
        }
    }

    Write-Host "==> Signing package" -ForegroundColor Cyan
    $signtool = Find-SdkTool "signtool.exe"
    & $signtool sign /fd SHA256 /f $PfxPath /p $PfxPassword $MsixPath
    if ($LASTEXITCODE -ne 0) { throw "signtool failed with exit code $LASTEXITCODE" }
}

Write-Host "==> Done: $MsixPath" -ForegroundColor Green

if ($Install) {
    if (-not $Sign) {
        Write-Host "==> -Install requires a signed, trusted package. Re-run with -Sign too." -ForegroundColor Red
    } else {
        Write-Host "==> Installing" -ForegroundColor Cyan
        Add-AppxPackage -Path $MsixPath
    }
}
