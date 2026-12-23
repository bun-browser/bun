# Called by build.rs for Windows x64 release builds. Only the publisher needs 7-Zip.
$ErrorActionPreference = 'Stop'
$version = '159.0.4402.78'
$url = "https://msedge.sf.dl.delivery.mp.microsoft.com/filestreamingservice/files/bedba21e-005c-4139-81c2-3d01146d4940/Microsoft.WebView2.FixedVersionRuntime.$version.x64.cab"
$expected = 'D54077F554CD2C9091184320396A4264DC21507C21C5985B487287AB9840682A'
$root = Join-Path $PSScriptRoot '..\target'
$cab = Join-Path $root "webview2-$version.cab"
$archive = Join-Path $root "webview2-$version.7z"
$stamp = "$archive.sha256"
New-Item $root -ItemType Directory -Force | Out-Null
if (!(Test-Path $archive) -or !(Test-Path $stamp) -or
    (Get-FileHash $archive).Hash -ne (Get-Content $stamp -Raw).Trim()) {
    $zip = "$env:ProgramFiles\7-Zip\7z.exe"
    if (!(Test-Path $zip)) { $zip = (Get-Command 7z.exe -ErrorAction Stop).Source }
    if (!(Test-Path $cab)) {
        curl.exe --fail --location --retry 3 --proto '=https' -sS -o "$cab.part" $url
        if ($LASTEXITCODE) { throw 'Fixed Version download failed' }
        Move-Item "$cab.part" $cab -Force
    }
    if ((Get-FileHash $cab).Hash -ne $expected) { throw "Invalid CAB SHA-256: $cab" }
    $sig = Get-AuthenticodeSignature $cab
    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch '^CN=Microsoft Corporation,') {
        throw 'Invalid Microsoft CAB signature'
    }
    $work = New-Item (Join-Path $root ([guid]::NewGuid())) -ItemType Directory
    try {
        & $zip x $cab "-o$work" -y -bso0
        if ($LASTEXITCODE) { throw 'Cannot unpack WebView2' }
        Push-Location (Join-Path $work "Microsoft.WebView2.FixedVersionRuntime.$version.x64")
        try {
            if ((Get-Item msedgewebview2.exe).VersionInfo.ProductVersion -ne $version) { throw 'Wrong engine version' }
            & $zip a -t7z -mx=9 -m0=BCJ -m1=LZMA2:d=128m -ms=on -mmt=2 -mtc=off -mta=off -mtm=off -bso0 "$work\fixed.7z" '*'
            if ($LASTEXITCODE) { throw 'Cannot compress WebView2' }
        } finally { Pop-Location }
        Move-Item "$work\fixed.7z" $archive -Force
        (Get-FileHash $archive).Hash | Set-Content $stamp -Encoding ascii
    } finally { Remove-Item $work -Recurse -Force }
}
Write-Output "$version $((Get-Content $stamp -Raw).Trim().ToLowerInvariant())"
