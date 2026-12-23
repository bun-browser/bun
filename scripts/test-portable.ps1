# Run in an isolated Windows desktop session. No registry changes or shortcuts.
param([Parameter(Mandatory)][string]$Artifacts, [string]$Previous)
$ErrorActionPreference = 'Stop'
$files = @(Get-ChildItem $Artifacts -Filter 'Bun-*.exe' -File)
if ($files.Count -ne 1) { throw 'Expected one portable Windows executable' }
$browser = $files[0].FullName
$version = $files[0].VersionInfo.ProductVersion.Trim()
$setup = Join-Path (Resolve-Path $Artifacts) "BunSetup-$version.exe"
if (!(Test-Path $setup)) { throw "Missing $setup" }
$expected = (Get-FileHash $browser).Hash
if (!$Previous) { $Previous = $browser }

$work = (New-Item -ItemType Directory -Path "$env:TEMP\Bun test $([guid]::NewGuid())").FullName
$stage = (New-Item -ItemType Directory -Path "$work\bun-update-test").FullName
$dest = (New-Item -ItemType Directory -Path "$work\Portable copy").FullName
$app = "$dest\My Bun.exe"
$data = "$work\My profile"
Write-Host "Test directory: $work"
Copy-Item $Previous $app
$before = (Get-FileHash $app).Hash
$payload = "$stage\Bun-$version.exe"

# Test the original lightweight installer separately, without registering it.
$legacy = "$work\Lightweight setup"
$argsCommon = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCLOSEAPPLICATIONS /PORTABLE=1 /NOICONS"
$install = Start-Process $setup -PassThru -ArgumentList "$argsCommon `"/DIR=$legacy`" `"/LOG=$work\setup.log`""
if (!$install.WaitForExit(90000) -or $install.ExitCode -ne 0 -or !(Test-Path "$legacy\bun.exe") -or (Test-Path "$legacy\unins*.exe")) {
    throw 'Lightweight setup failed'
}
Copy-Item $browser $payload
$failure = Start-Process $payload -PassThru -ArgumentList "--apply-portable-update 0 `"$data`""
if (!$failure.WaitForExit(30000) -or $failure.ExitCode -eq 0 -or (Get-FileHash $app).Hash -ne $before) {
    throw 'Invalid PID was not rejected safely'
}
$old = Start-Process $app -ArgumentList "--profile-dir `"$data`" -- http://127.0.0.1:1/" -PassThru
try {
    if (!$old.WaitForInputIdle(120000) -or $old.WaitForExit(4000)) { throw 'Browser failed to start' }
    $old.Refresh()
    if (!$old.MainWindowHandle) { throw 'Missing original window' }
    $start = [Diagnostics.ProcessStartInfo]::new($payload, "--apply-portable-update $($old.Id) `"$data`"")
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $update = [Diagnostics.Process]::Start($start)
    $buffer = [byte[]]::new(1)
    $ready = $update.StandardOutput.BaseStream.ReadAsync($buffer,0,1)
    if (!$ready.Wait(60000) -or $ready.Result -ne 1 -or $buffer[0] -ne 49) { throw 'No readiness signal' }
    if ($update.WaitForExit(2000) -or $old.HasExited -or (Get-FileHash $app).Hash -ne $before) {
        throw 'Updater did not wait for the caller'
    }
    if (!$old.CloseMainWindow() -or !$old.WaitForExit(30000)) { throw 'Browser did not exit' }
    if (!$update.WaitForExit(90000) -or $update.ExitCode -ne 0) { throw "Update failed: $($update.ExitCode)" }
    $new = @(Get-CimInstance Win32_Process -Filter "Name='My Bun.exe'" | Where-Object { $_.ExecutablePath -eq $app })
    if ($new.Count -ne 1 -or $new[0].ProcessId -eq $old.Id -or !$new[0].CommandLine.Contains($data)) {
        throw 'Wrong process or profile'
    }
    $process = Get-Process -Id $new[0].ProcessId
    if (!$process.WaitForInputIdle(120000) -or $process.WaitForExit(4000)) { throw 'Relaunch failed' }
    $web = @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { $_.ParentProcessId -eq $process.Id })
    if (!$web -or ($web | Where-Object { $_.ExecutablePath -notlike "$env:LOCALAPPDATA\Bun\Fixed\*" })) { throw 'Wrong engine' }
    if ((Get-FileHash $app).Hash -ne $expected -or (Test-Path "$dest\unins*.exe")) { throw 'Wrong portable installation' }
    Write-Host "OK: $version, PID $($old.Id) -> $($process.Id), same profile, Fixed Version, SHA-256 verified"
} finally {
    Get-Process -Name 'My Bun' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $app } | ForEach-Object {
        [void]$_.CloseMainWindow()
        [void]$_.WaitForExit(30000)
    }
}
