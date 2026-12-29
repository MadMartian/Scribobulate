<#
.SYNOPSIS
    Install and uninstall the built installer for this user, and check TDD 32.29 to 32.31.

.DESCRIPTION
    Into a temporary folder, without a prompt:
      32.31  over an open copy it refuses, changes nothing and leaves the copy open;
      32.29  right after that copy is closed it installs, and right after the app is closed
             it uninstalls, leaving nothing, though gdbus.exe is still running each time;
      32.30  a copy that runs from another folder goes on running through both.

    An installation has one uninstall entry, one set of file associations and one Start menu
    folder per user, whatever folder it goes to. So where Scribobulate is installed already
    this says SKIPPED and does nothing: it would take that installation's entries away. On
    GitHub's machines nothing may be installed, and it fails instead.

    An installation for all users is never checked: it needs an administrator's approval.

.PARAMETER Setup
    The installer to check.
#>
param([Parameter(Mandatory)][string] $Setup)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$entry = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{7C4B9F2E-3A61-4D58-9E17-6B0D2F8A5C43}_is1'
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Scribobulate'
if ((Test-Path "HKCU:\$entry") -or (Test-Path "HKLM:\$entry") -or (Test-Path $menu)) {
    if ($env:GITHUB_ACTIONS) { throw 'FAILED: Scribobulate is installed here already, so nothing was checked' }
    Write-Host 'SKIPPED [32.29, 32.30, 32.31]: Scribobulate is installed here, and this would replace its entries' -ForegroundColor Yellow
    exit 0
}

# The runner's TEMP is a short path (RUNNER~1), and paths are compared as text below.
$temp = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }
$work = Join-Path $temp "scrib-installer-$PID"
$app = Join-Path $work 'app'
$other = Join-Path $work 'other'
$exe = Join-Path $app 'bin\scribobulate.exe'
$started = New-Object Collections.ArrayList

function Assert([bool] $Holds, [string] $What) {
    if (-not $Holds) { throw "FAILED: $What" }
    Write-Host "  ok: $What"
}

# Runs an installer or uninstaller without questions and returns its exit code. With -BusHeld
# the session bus's file stays in use until four seconds after the start: by itself the bus
# may be gone before a slow machine gets as far as looking for it.
function Invoke-Setup([string] $File, [string] $Log, [string[]] $More, [switch] $BusHeld) {
    if (Test-Path $Log) { Remove-Item $Log }
    $hold = if ($BusHeld) { [IO.File]::Open("$app\bin\gdbus.exe", 'Open', 'Read', 'Read') }
    try {
        $p = Start-Process $File -PassThru -ArgumentList (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$Log`"") + $More)
        [void] $p.Handle # Without it a finished process has no exit code to give.
        if ($hold) {
            for ($i = 0; $i -lt 300 -and -not (Test-Path $Log); $i++) { Start-Sleep -Milliseconds 100 }
            Start-Sleep 4
        }
    }
    finally { if ($hold) { $hold.Close() } }
    if (-not $p.WaitForExit(180000)) { throw "FAILED: $File did not end" }
    return $p.ExitCode
}

function Install-App([switch] $BusHeld) {
    return Invoke-Setup $Setup "$work\install.log" @('/CURRENTUSER', '/TASKS=""', "/DIR=`"$app`"") -BusHeld:$BusHeld
}

# The uninstaller goes on in a copy of itself after the process started here has ended.
function Uninstall-App([switch] $BusHeld) {
    $code = Invoke-Setup "$app\unins000.exe" "$work\uninstall.log" @() -BusHeld:$BusHeld
    if ($code -eq 0) {
        for ($i = 0; $i -lt 100 -and (Test-Path $app); $i++) { Start-Sleep -Milliseconds 200 }
    }
    return $code
}

function Assert-Waited([string] $Log) {
    $waits = @(Select-String $Log -Pattern 'and (\d+) ms for the session bus' | ForEach-Object { [int] $_.Matches[0].Groups[1].Value })
    Assert (@($waits | Where-Object { $_ -gt 0 }).Count -gt 0) "32.29 it waited for the session bus ($($waits -join ', ') ms)"
}

function Open-App([string] $Path) {
    $p = Start-Process $Path -PassThru
    [void] $p.Handle
    [void] $started.Add($p)
    for ($i = 0; $i -lt 300; $i++) {
        $p.Refresh()
        if ($p.HasExited) { throw "FAILED: $Path ended at once" }
        if ($p.MainWindowHandle -ne 0) { Start-Sleep 2; return $p }
        Start-Sleep -Milliseconds 200
    }
    throw "FAILED: $Path opened no window"
}

function Close-App($Process) {
    [void] $Process.CloseMainWindow()
    if (-not $Process.WaitForExit(30000)) { throw 'FAILED: the app did not close' }
    # Or there would have been nothing to wait for, and the check would prove nothing.
    Assert (@(Get-Process gdbus -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$app\*" }).Count -eq 1) 'its session bus outlives the app'
}

$state = $env:XDG_STATE_HOME
New-Item -ItemType Directory -Force $work | Out-Null
try {
    $env:XDG_STATE_HOME = Join-Path $work 'state'
    Assert ((Install-App) -eq 0) 'a first install'
    Copy-Item $app $other -Recurse

    $open = Open-App $exe
    $license = Join-Path $app 'LICENSE'
    Set-Content $license 'not replaced' -Encoding ascii
    Assert ((Install-App) -eq 7) '32.31 an install over an open copy is refused'
    Assert (-not $open.HasExited) '32.31 the copy is still open'
    Assert ((Get-Content $license -Raw) -match 'not replaced') '32.31 nothing was changed'
    $files = @(Get-ChildItem $app -Recurse -File).Count
    Assert ((Uninstall-App) -ne 0) 'an uninstall with the app open is refused'
    Assert ((-not $open.HasExited) -and (@(Get-ChildItem $app -Recurse -File).Count -eq $files)) 'the copy is still open, and whole'
    Close-App $open
    Assert ((Install-App -BusHeld) -eq 0) '32.29 an install right after closing'
    Assert-Waited "$work\install.log"
    Assert ((Get-Content $license -Raw) -notmatch 'not replaced') '32.29 the files are the new ones'

    Close-App (Open-App $exe)
    Assert ((Uninstall-App -BusHeld) -eq 0) '32.29 an uninstall right after closing'
    Assert-Waited "$work\uninstall.log"
    Assert (-not (Test-Path $app)) '32.29 it leaves nothing'

    $away = Open-App (Join-Path $other 'bin\scribobulate.exe')
    Assert ((Install-App) -eq 0) '32.30 an install beside a copy running elsewhere'
    Assert ((Uninstall-App) -eq 0) '32.30 an uninstall beside it'
    Assert (-not (Test-Path $app)) '32.30 it leaves nothing'
    Assert (-not $away.HasExited) '32.30 that copy is still running'
}
finally {
    $env:XDG_STATE_HOME = $state
    foreach ($p in $started) { if (-not $p.HasExited) { $p.Kill(); $p.WaitForExit() } }
    $code = if (Test-Path "$app\unins000.exe") { Uninstall-App } else { 0 }
    $left = Test-Path "HKCU:\$entry"
    # The session bus is the last to let go of the folder. One that is still installed is
    # kept, for its uninstaller.
    for ($i = 0; $i -lt 50 -and -not $left -and (Test-Path $work); $i++) {
        Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 200
    }
    if ($left) { Write-Host "STILL INSTALLED in $app (uninstaller exit $code). Uninstall it, or every later run skips." -ForegroundColor Red }
}
if ($left) { throw 'FAILED: the installation could not be removed' }
Write-Host 'installer checked: TDD 32.29, 32.30, 32.31' -ForegroundColor Green
