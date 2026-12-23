param([string]$PackageDir)
$ErrorActionPreference = 'Stop'
if ($env:BUN_SYSTEM_WEBVIEW2 -eq '1') { throw 'Unset BUN_SYSTEM_WEBVIEW2 before building portable Bun.' }
$root = Split-Path $PSScriptRoot
Set-Location $root
$v = & "$PSScriptRoot/version.ps1" -Mode Print
& "$PSScriptRoot/version.ps1" -Mode Check
cargo build --locked --release -p bun-browser --features MCP-server
if ($LASTEXITCODE) { throw 'Browser build failed' }

# Separate candidate files from the original release, even on a rebuild.
$out = Join-Path $root "dist/candidate/v$v"
$feed = Join-Path $root 'dist/candidate/updates'
$site = Join-Path $root "site-deploy/release/bun-$v/site"
New-Item $out,"$feed/v$v" -ItemType Directory -Force | Out-Null
$portable = "$out/Bun-$v.exe"
Copy-Item target/release/bun-browser.exe $portable -Force
$size = (Get-Item $portable).Length
if ($size -gt 512MB) { throw 'Browser exceeds updater size limit' }
if (!$PackageDir) {
    Write-Host "Portable: $portable. Supply -PackageDir to prepare the complete release and feeds."
    return
}

# The independently packaged lightweight installer must stay byte-for-byte intact.
$setup = "BunSetup-$v.exe"
Copy-Item "$PackageDir/$setup" $out -Force
$packages = @("Bun-$v.exe","BunSetup-$v.exe")
$linux = @("BunSetup-$v-linux-x86_64.run","bun_${v}_amd64.deb","bun-$v-1.x86_64.rpm","Bun-$v-x86_64.AppImage")
foreach ($name in $linux) { Copy-Item "$PackageDir/$name" $out -Force }
$packages += $linux
$targets = [ordered]@{ windows = $setup; linux = $linux[0] }
$hashes = @{}
[Array]::Sort($packages, [StringComparer]::Ordinal)
$sums = foreach ($name in $packages) {
    $hashes[$name] = (Get-FileHash "$out/$name").Hash.ToLowerInvariant()
    "$($hashes[$name])  $name"
}
[IO.File]::WriteAllText("$out/SHA256SUMS", ($sums -join "`n") + "`n")
Copy-Item "$out/SHA256SUMS" $feed -Force
Copy-Item "$out/SHA256SUMS" "$feed/v$v" -Force
foreach ($os in $targets.Keys) {
    $name = $targets[$os]
    $manifest = [ordered]@{
        version = $v
        url = "https://github.com/bun-browser/bun/releases/download/v$v/$name"
        sha256 = $hashes[$name]
        size = (Get-Item "$out/$name").Length
        notes = "Bun Browser $v - Windows x64. Setup requires Microsoft Edge WebView2 Runtime. Finish downloads and save your work before updating."
    }
    $file = "latest-$os.json"
    if ($os -eq 'linux') {
        $manifest.notes = "Bun Browser $v - Linux x64 (GTK 3, WebKitGTK 4.1)"
    }
    $json = ($manifest | ConvertTo-Json).Replace("`r`n", "`n")
    [IO.File]::WriteAllText("$feed/$file", $json + "`n")
    Copy-Item "$feed/$file" "$feed/v$v" -Force
    if (Test-Path $site) { Copy-Item "$feed/$file" $site -Force }
}
& "$PSScriptRoot/version.ps1" -Artifacts $out -Feed $feed
Write-Host "Candidate: $out"
