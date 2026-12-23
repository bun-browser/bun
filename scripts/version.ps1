param(
    [ValidateSet('Check','Sync','Print')][string]$Mode = 'Check',
    [string]$Tag,
    [string]$Site,
    [string]$Artifacts,
    [string]$Feed
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Set-Location $root
$cargo = Get-Content Cargo.toml -Raw
if ($cargo -notmatch '(?ms)^\[workspace\.package\]\s*version\s*=\s*"(\d+\.\d+\.\d+)"') { throw 'Expected workspace.package.version' }
$v = $Matches[1]
if ($Mode -eq 'Print') { return $v }
if ($Tag -and $Tag -cne "v$v") { throw "Git tag $Tag differs from Cargo v$v" }
$encoding = [Console]::OutputEncoding
try {
    [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
    $workspace = cargo metadata --format-version 1 --locked --no-deps | ConvertFrom-Json
} finally { [Console]::OutputEncoding = $encoding }
if ($LASTEXITCODE -or !$workspace.packages) { throw 'cargo metadata failed' }
foreach ($p in $workspace.packages) {
    if ($p.version -cne $v) { throw "Cargo version mismatch: $($p.name)" }
    if ((Get-Content Cargo.lock -Raw) -notmatch ('name = "' + $p.name + '"\s+version = "' + [regex]::Escape($v) + '"')) {
        throw "Stale Cargo.lock: $($p.name)"
    }
}
if (!$Site -and (Test-Path site-deploy/release)) { $Site = "site-deploy/release/bun-$v/site" }
$paths = @('README.md', 'docs/INSTALL.ru.md', 'docs/MCP.md', "docs/releases/$v.md")
if ($Site) { $paths += @("$Site/index.html", "$Site/privacy.html", "$Site/i18n.js") }
# Do not rewrite dependency versions, unrelated links or loopback IPs in docs/MCP.md.
$pattern = '(?i)(?<=Bun |Bun Browser |bun[-_]|BunSetup-|/bun/releases/(?:tag|download)/v|\?v=|"softwareVersion":\s*")\d+\.\d+\.\d+(?!\d|\.\d)'
foreach ($path in $paths) {
    $text = Get-Content -LiteralPath $path -Encoding UTF8 -Raw
    $updated = $text -creplace $pattern, $v
    if ($updated -cne $text) {
        if ($Mode -ne 'Sync') { throw "Version mismatch in $path (expected $v)" }
        [IO.File]::WriteAllText((Resolve-Path $path), $updated)
    }
}
if (Test-Path package.json) {
    if ((Get-Content package.json -Raw | ConvertFrom-Json).version -ne $v) { throw 'package.json mismatch' }
}
if ($Artifacts) {
    $files = @("Bun-$v.exe","BunSetup-$v.exe")
    $linux = @("BunSetup-$v-linux-x86_64.run","bun_${v}_amd64.deb","bun-$v-1.x86_64.rpm","Bun-$v-x86_64.AppImage")
    if (Test-Path "$Artifacts/$($linux[0])") { $files += $linux }
    foreach ($name in @("Bun-$v.exe","BunSetup-$v.exe")) {
        $pe = (Get-Item "$Artifacts/$name").VersionInfo
        if ($pe.ProductVersion.Trim() -ne $v -or "$($pe.FileMajorPart).$($pe.FileMinorPart).$($pe.FileBuildPart).$($pe.FilePrivatePart)" -ne "$v.0") {
            throw "PE version mismatch: $name"
        }
    }
    $sums = @(Get-Content "$Artifacts/SHA256SUMS")
    $actual = @(Get-ChildItem $Artifacts -File | Where-Object Name -ne 'SHA256SUMS')
    if ($sums.Count -ne $files.Count -or $actual.Count -ne $files.Count) { throw 'Incomplete or mixed artifact set' }
    $hashes = @{}
    foreach ($name in $files) {
        $hashes[$name] = (Get-FileHash -LiteralPath "$Artifacts/$name").Hash.ToLowerInvariant()
        if ($actual.Name -cnotcontains $name -or $sums -cnotcontains "$($hashes[$name])  $name") { throw "Unverified artifact $name" }
    }
    if ($v -eq '2.0.2' -and $hashes["BunSetup-$v.exe"] -cne 'bb776ce216c77a0ce9159cdc7f1bbd328ca83756ba30f5017feafe5beed9dc11') {
        throw 'Expected the original lightweight installer for this release'
    }
    if (!$Feed) { $Feed = Join-Path (Split-Path (Resolve-Path $Artifacts)) 'updates' }
    foreach ($dir in $Feed,"$Feed/v$v") {
        if ((Get-FileHash "$dir/SHA256SUMS").Hash -ne (Get-FileHash "$Artifacts/SHA256SUMS").Hash) {
            throw "SHA256SUMS mismatch: $dir"
        }
    }
}
if ($Mode -eq 'Check') {
    foreach ($os in @('windows','linux')) {
        $name = if ($os -eq 'windows') { "BunSetup-$v.exe" } else { "BunSetup-$v-linux-x86_64.run" }
        if ($Artifacts -and $files -cnotcontains $name) { continue }
        $dirs = @()
        if ($Feed) { $dirs += $Feed,"$Feed/v$v" }
        if ($Site -and ($Artifacts -or (Test-Path "$Site/latest-$os.json"))) { $dirs += $Site }
        foreach ($dir in $dirs) {
            $file = "$dir/latest-$os.json"
            $m = Get-Content $file -Raw -Encoding UTF8 | ConvertFrom-Json
            if (($m.PSObject.Properties.Name -join ',') -cne 'version,url,sha256,size,notes' -or
                $m.version -cne $v -or $m.url -cne "https://github.com/bun-browser/bun/releases/download/v$v/$name" -or
                $m.notes -isnot [string] -or $m.sha256 -cnotmatch '^[a-f0-9]{64}$' -or $m.size -le 0 -or $m.size -gt 512MB) {
                throw "Invalid manifest: $file"
            }
            if ($Artifacts -and ($m.size -ne (Get-Item "$Artifacts/$name").Length -or $m.sha256 -cne $hashes[$name])) {
                throw "Manifest mismatch: $file"
            }
            if ($Feed -and (Get-FileHash $file).Hash -ne (Get-FileHash "$Feed/latest-$os.json").Hash) {
                throw "Feed copies differ: $file"
            }
        }
    }
}
Write-Host "Bun $v OK"
