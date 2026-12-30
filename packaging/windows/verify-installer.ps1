<#
.SYNOPSIS
    Install and uninstall the built installer for this user, and check TDD 32.29 to 32.32.

.DESCRIPTION
    Into a temporary folder, without a prompt:
      32.31  over an open copy it refuses, changes nothing and leaves the copy open;
      32.29  right after that copy is closed it installs, and right after the app is closed
             it uninstalls, leaving nothing, though gdbus.exe is still running each time;
      32.30  a copy that runs from another folder goes on running through both;
      32.32  when it fails half way, every file of the installation is as it was. A file it
             has to replace is held open to make it fail. The user's own files in the same
             folder stay as they are, and so does one saved meanwhile. When it fails after the
             last file, the shortcuts and file associations that are gone are named, and the
             next install brings them back. On GitHub's machines, where this has an
             administrator's rights, a disk that fills up is tried as well.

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
    Write-Host 'SKIPPED [32.29 to 32.32]: Scribobulate is installed here, and this would replace its entries' -ForegroundColor Yellow
    exit 0
}

# The runner's TEMP is a short path (RUNNER~1), and paths are compared as text below.
$temp = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }
$work = Join-Path $temp "scrib-installer-$PID"
$app = Join-Path $work 'app'
$other = Join-Path $work 'other'
$exe = Join-Path $app 'bin\scribobulate.exe'
$started = New-Object Collections.ArrayList
$buses = New-Object Collections.ArrayList

function Assert([bool] $Holds, [string] $What) {
    if (-not $Holds) { throw "FAILED: $What" }
    Write-Host "  ok: $What"
}

# Runs an installer or uninstaller without questions and returns its exit code. With -BusHeld
# the session bus's file stays in use until four seconds after the start: by itself the bus
# may be gone before a slow machine gets as far as looking for it. $Meanwhile is run while it
# is at work.
function Invoke-Setup([string] $File, [string] $Log, [string[]] $More, [switch] $BusHeld, [scriptblock] $Meanwhile) {
    if (Test-Path $Log) { Remove-Item $Log }
    $hold = if ($BusHeld) { [IO.File]::Open("$app\bin\gdbus.exe", 'Open', 'Read', 'Read') }
    try {
        $p = Start-Process $File -PassThru -ArgumentList (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$Log`"") + $More)
        [void] $p.Handle # Without it a finished process has no exit code to give.
        if ($Meanwhile) {
            & $Meanwhile
            Assert (-not $p.HasExited) 'that was done while it was at work'
        }
        if ($hold) {
            for ($i = 0; $i -lt 300 -and -not (Test-Path $Log); $i++) { Start-Sleep -Milliseconds 100 }
            Start-Sleep 4
        }
    }
    finally { if ($hold) { $hold.Close() } }
    if (-not $p.WaitForExit(180000)) { throw "FAILED: $File did not end" }
    return $p.ExitCode
}

function Install-App([switch] $BusHeld, [string] $Into = $app, [scriptblock] $Meanwhile) {
    return Invoke-Setup $Setup "$work\install.log" @('/CURRENTUSER', '/TASKS=""', "/DIR=`"$Into`"") -BusHeld:$BusHeld -Meanwhile $Meanwhile
}

# The uninstaller goes on in a copy of itself after the process started here has ended.
function Uninstall-App([switch] $BusHeld, [string] $From = $app) {
    $code = Invoke-Setup "$From\unins000.exe" "$work\uninstall.log" @() -BusHeld:$BusHeld
    if ($code -eq 0) {
        for ($i = 0; $i -lt 100 -and (Test-Path "$From\unins000.exe"); $i++) { Start-Sleep -Milliseconds 200 }
        for ($i = 0; $i -lt 20 -and (Test-Path $From); $i++) { Start-Sleep -Milliseconds 100 }
    }
    return $code
}

function Assert-Waited([string] $Log) {
    $waits = @(Select-String $Log -Pattern 'and (\d+) ms for the session bus' | ForEach-Object { [int] $_.Matches[0].Groups[1].Value })
    Assert (@($waits | Where-Object { $_ -gt 0 }).Count -gt 0) "32.29 it waited for the session bus ($($waits -join ', ') ms)"
}

# However long a slow machine takes over it.
function Assert-BusEnded {
    foreach ($b in $buses) {
        Assert ($b.Process.WaitForExit(180000)) '32.29 the session bus ended by itself'
        Assert ($b.Process.ExitTime -gt $b.Gone) ("32.29 {0:n1} s after the window" -f ($b.Process.ExitTime - $b.Gone).TotalSeconds)
    }
    $buses.Clear()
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

# Closes the app and checks what 32.29 is about: the session bus that it started from its own
# folder is still running when its last window has gone, and ends by itself later.
function Close-App($Process) {
    $bus = @(Get-Process gdbus -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$work\*" })
    foreach ($b in $bus) { [void] $b.Handle } # Without it it has no time of its end to give.
    [void] $Process.CloseMainWindow()
    for ($i = 0; $i -lt 2400; $i++) {
        $Process.Refresh()
        if ($Process.HasExited -or $Process.MainWindowHandle -eq 0) { break }
        Start-Sleep -Milliseconds 50
    }
    $gone = Get-Date
    if ($bus.Count -gt 0) {
        [void] $buses.Add(@{ Process = $bus[0]; Gone = $gone })
        Assert (-not $bus[0].HasExited) '32.29 the session bus is still running when the last window has gone'
    }
    elseif ($env:GITHUB_ACTIONS) { throw 'FAILED: the app started no session bus from its folder' }
    else { Write-Host '  SKIPPED [32.29 the real session bus]: the app uses one that another program started' -ForegroundColor Yellow }
    # Its windows are gone at once; the process itself has taken a minute to end on a slow
    # virtual machine. The bus may end first, so Invoke-Setup holds its file (-BusHeld).
    if (-not $Process.WaitForExit(120000)) { throw 'FAILED: the app did not close' }
}

# The hash of every file under a folder, by its path there.
function Get-Files([string] $Root) {
    $found = @{}
    foreach ($f in Get-ChildItem $Root -Recurse -File -Force) {
        $found[$f.FullName.Substring($Root.Length + 1)] = (Get-FileHash -LiteralPath $f.FullName).Hash
    }
    return $found
}

function Compare-Files([hashtable] $Was, [hashtable] $Is) {
    $wrong = @($Was.Keys | Where-Object { $Is[$_] -ne $Was[$_] }) + @($Is.Keys | Where-Object { -not $Was.ContainsKey($_) })
    return @($wrong | Sort-Object)
}

# What undo.iss rests on: Setup replaces each file by a new one, and writes into the old one
# only where undo.iss makes a copy. A second name for each file shows which. Every file is
# another than the one it installs, or one written in place would look untouched.
function Assert-FilesReplaced {
    Set-OldVersion $app
    $probe = Join-Path $work 'probe'
    $was = Get-Files $app
    foreach ($name in $was.Keys) {
        New-Item -ItemType Directory -Force (Split-Path "$probe\$name") | Out-Null
        New-Item -ItemType HardLink -Path "$probe\$name" -Value "$app\$name" | Out-Null
    }
    $linked = @(Get-ChildItem $probe -Recurse -File -Force).Count
    Assert (($linked -eq $was.Count) -and ($linked -gt 100)) "all $linked files have a second name"
    Assert ((Install-App) -eq 0) 'an install over them'
    $written = @(Compare-Files $was (Get-Files $probe))
    Assert (($written -join ', ') -eq 'unins000.dat') "32.32 written in place: $($written -join ', ')"
    $changed = @(Compare-Files $was (Get-Files $app))
    Assert ($changed.Count -ge $linked - 1) "and $($changed.Count) files are other than before"
    Remove-Item $probe -Recurse -Force
}

# Makes the installation in $Root look like another version: every file has other bytes (one
# more at its end, which harms no program), and one the new version has is missing.
function Set-OldVersion([string] $Root) {
    Remove-Item "$Root\LICENSE"
    foreach ($f in Get-ChildItem $Root -Recurse -File -Force) {
        if ($f.Name -like 'unins000.*') { continue }
        $s = [IO.File]::Open($f.FullName, 'Append')
        try { $s.WriteByte(10) } finally { $s.Close() }
    }
}

# The uninstaller and its list are put back however early it fails, so they do not count.
function Assert-PutBack([hashtable] $Was, [string] $Root, [string] $Case, [int] $AtLeast) {
    Assert (@(Select-String "$work\install.log" -Pattern 'Undo: \d+ files put back, 0 things not').Count -eq 1) "32.32 $Case`: nothing could not be put back"
    $back = @(Select-String "$work\install.log" -Pattern 'Undo: put back (.+)$' | Where-Object { $_.Matches[0].Groups[1].Value -notlike '*\unins000.*' }).Count
    Assert ($back -ge $AtLeast) "32.32 $Case`: $back of the app's files put back, at least $AtLeast"
    $wrong = @(Compare-Files $Was (Get-Files $Root))
    Assert ($wrong.Count -eq 0) "32.32 $Case`: every file is as it was ($(($wrong | Select-Object -First 5) -join ', '))"
    Assert (-not (Test-Path "$Root\scribobulate-undo-files")) "32.32 $Case`: what was kept is removed"
}

function Assert-FailureUndone {
    # In the order Setup copies them.
    $order = @(Select-String "$work\install.log" -Pattern 'Dest filename: (.+)$' |
        ForEach-Object { $_.Matches[0].Groups[1].Value } | Where-Object { $_ -like "$app\*" -and $_ -notlike '*\unins000.*' })
    Assert ($order.Count -gt 100) "the order of $($order.Count) files is known"
    Set-OldVersion $app
    # One that is left out is named, for whoever looks for what did not come back.
    $empty = Join-Path $work 'empty'
    New-Item -ItemType Directory -Force $empty | Out-Null
    New-Item -ItemType Junction -Path "$app\share\link" -Value $empty | Out-Null
    # The user's own, below a folder of ours: saved while Setup is at work, the new text stays.
    $own = 'share\my own.txt'
    Set-Content "$app\$own" 'old' -Encoding ascii
    $was = Get-Files $app
    $save = {
        for ($i = 0; $i -lt 600 -and -not (Test-Path "$app\scribobulate-undo-files\$own"); $i++) { Start-Sleep -Milliseconds 100 }
        if (-not (Test-Path "$app\scribobulate-undo-files\$own")) { throw 'FAILED: Setup had not kept the files after 60 s' }
        Set-Content "$work\saved.txt" 'new' -Encoding ascii
        Move-Item "$work\saved.txt" "$app\$own" -Force
        $was[$own] = (Get-FileHash -LiteralPath "$app\$own").Hash
    }
    foreach ($at in 20, ($order.Count - 2)) {
        $held = $order[$at]
        # Early there would be no time to save anything.
        $meanwhile = if ($at -ne 20) { $save }
        $hold = [IO.File]::Open($held, 'Open', 'Read', 'Read')
        try { $code = Install-App -Meanwhile $meanwhile } finally { $hold.Close() }
        Assert ($code -ne 0) "32.32 it fails at file $at, $(Split-Path $held -Leaf), in use"
        Assert-PutBack $was $app "file $at" ($at - 1) # LICENSE was not there to be put back.
        Assert (@(Select-String "$work\install.log" -SimpleMatch -Pattern "NOT kept: $app\share\link").Count -eq 1) '32.32 a link inside is named as not kept'
    }
    Assert ((Get-Content -LiteralPath "$app\$own") -eq 'new') "32.32 the user's file saved meanwhile is as it was saved"
    Remove-Item -LiteralPath "$app\$own"
    (Get-Item "$app\share\link").Delete()
}

# Shortcuts and registry entries are made after the last file, and Setup's own undo removes
# them. One key that cannot be written makes it fail there; that undo removes the key.
function Assert-LateFailureTold {
    $was = Get-Files $app
    $shortcut = Join-Path $menu 'Scribobulate.lnk'
    $program = 'HKCU:\Software\Classes\Scribobulate.Document'
    Assert ((Test-Path $shortcut) -and (Test-Path $program)) 'a shortcut and the file association are there'
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Scribobulate\Capabilities\FileAssociations', $true)
    try {
        $access = $key.GetAccessControl()
        $access.AddAccessRule((New-Object Security.AccessControl.RegistryAccessRule([Security.Principal.WindowsIdentity]::GetCurrent().User, 'SetValue', 'Deny')))
        $key.SetAccessControl($access)
    }
    finally { $key.Close() }
    Assert ((Install-App) -ne 0) '32.32 it fails after the last file'
    Assert (-not (Test-Path $shortcut) -and -not (Test-Path $program)) 'the shortcut and the file association are gone'
    $kept = Join-Path $app 'scribobulate-undo-files'
    $list = @(Get-Content "$kept\not-put-back.txt" -Encoding UTF8)
    Assert (($list -contains "the shortcut $shortcut") -and ($list -contains 'the registry key Software\Classes\Scribobulate.Document')) "32.32 the $($list.Count) things that are missing are listed"
    $is = Get-Files $app
    foreach ($name in @($is.Keys)) { if ($name -like 'scribobulate-undo-files\*') { $is.Remove($name) } }
    $wrong = @(Compare-Files $was $is)
    Assert ($wrong.Count -eq 0) "32.32 every file is as it was ($(($wrong | Select-Object -First 5) -join ', '))"
    # The next one to fail finds the shortcut gone already, and names it all the same.
    $hold = [IO.File]::Open("$app\scribobulate.ico", 'Open', 'Read', 'Read')
    try { Assert ((Install-App) -ne 0) '32.32 the next one fails too' } finally { $hold.Close() }
    $again = @(Get-Content "$kept\not-put-back.txt" -Encoding UTF8)
    Assert (@($list | Where-Object { $again -notcontains $_ }).Count -eq 0) "32.32 all $($list.Count) are still listed"
    Assert ((Install-App) -eq 0) 'the next install'
    Assert ((Test-Path $shortcut) -and (Test-Path $program) -and -not (Test-Path $kept)) '32.32 it brings them back, and removes the list'
}

# Makes what an interrupted Setup leaves, with a link in it to $To.
function New-Leftover([string] $To) {
    $kept = "$app\scribobulate-undo-files"
    New-Item -ItemType Directory -Force "$kept\bin" | Out-Null
    Set-Content "$kept\made-by-scribobulate-setup.txt" '' -Encoding ascii
    New-Item -ItemType HardLink -Path "$kept\bin\gdbus.exe" -Value "$app\bin\gdbus.exe" | Out-Null
    Copy-Item "$app\unins000.exe" $kept
    New-Item -ItemType Junction -Path "$kept\link" -Value $To | Out-Null
    return $kept
}

function Assert-LeftoverRemoved {
    $away = Join-Path $work 'away'
    New-Item -ItemType Directory -Force $away | Out-Null
    Set-Content "$away\keep.txt" 'keep' -Encoding ascii
    $kept = New-Leftover $away
    Assert ((Install-App) -eq 0) 'an install over what an interrupted one left'
    Assert (-not (Test-Path $kept)) '32.32 what it left is gone'
    Assert (Test-Path "$away\keep.txt") '32.32 a link in it was not followed'

    New-Item -ItemType Junction -Path $kept -Value $away | Out-Null
    Set-Content "$away\made-by-scribobulate-setup.txt" '' -Encoding ascii
    Assert ((Install-App) -eq 0) 'an install with a link in its place'
    Assert ((Test-Path $kept) -and (@(Get-ChildItem $away).Count -eq 2)) '32.32 that link and what it leads to are left alone'
    (Get-Item $kept).Delete()

    # A folder of Setup's own that has lost its marker is empty. Left so when Setup was cut
    # off after making it, or could not remove it because a program is in it, as here.
    $kept = New-Leftover $away
    $in = Start-Process "$env:SystemRoot\System32\ping.exe" '-n 600 127.0.0.1' -WorkingDirectory $kept -PassThru -WindowStyle Hidden
    [void] $in.Handle
    [void] $started.Add($in)
    Assert ((Install-App) -eq 0) 'an install while a program is in what is left'
    Assert ((Test-Path $kept) -and (@(Get-ChildItem $kept -Force).Count -eq 0)) '32.32 that folder is left, empty'
    $in.Kill(); $in.WaitForExit()
    Assert ((Install-App) -eq 0) 'the next install'
    Assert (-not (Test-Path $kept)) '32.32 the empty folder is gone'
    Assert (@(Select-String "$work\install.log" -Pattern 'Undo: the installed files are kept').Count -eq 1) '32.32 and a failure would be undone again'
}

# While another Setup of ours is at work nothing is touched.
function Assert-OneAtATime {
    Set-OldVersion $app # Or a file replaced by the same one would look untouched.
    $was = Get-Files $app
    # Seen from every session. The first is held by any Setup for this user, the second by one
    # for all users too, when it works in the same folder.
    $sha = [Security.Cryptography.SHA256]::Create()
    $digest = [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::Unicode.GetBytes($app.ToLowerInvariant()))).Replace('-', '').ToLowerInvariant()
    $names = [ordered] @{ 'another of this user' = [Environment]::UserName.ToLowerInvariant(); 'one for all users in this folder' = "in.$digest" }
    foreach ($whose in $names.Keys) {
        $turn = New-Object Threading.Mutex($true, "Global\com.extollit.scribobulate.update.installing.$($names[$whose])")
        try {
            Assert ((Install-App) -ne 0) "32.32 an install during $whose is refused"
            Assert ((Uninstall-App) -ne 0) '32.32 and so is an uninstall'
        }
        finally { $turn.ReleaseMutex(); $turn.Dispose() }
    }
    Assert (@(Compare-Files $was (Get-Files $app)).Count -eq 0) '32.32 and both change nothing'
}

# In a folder with the user's own things, whatever they are called, those stay as they are
# through an install, one that fails and an uninstall. An administrator reaches the
# installation by a link; Inno Setup goes through no other user's (error 448).
function Assert-UsersFilesKept([string[]] $Names, [switch] $Undone) {
    $mine = Join-Path $work 'mine'
    $by = Join-Path $work 'by'
    foreach ($name in $Names) {
        New-Item -ItemType Directory -Force "$mine\$name\1" | Out-Null
        Set-Content "$mine\$name\1\own.txt" "of $name" -Encoding ascii
    }
    Set-Content "$mine\notes.txt" 'notes' -Encoding ascii
    $admin = ([Security.Principal.WindowsPrincipal] [Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole('Administrators')
    if ($admin) { New-Item -ItemType Junction -Path $by -Value $mine | Out-Null }
    else { $by = $mine; Write-Host '  SKIPPED [32.32 behind a link]: this needs an administrator' }
    # Named in the log only if Setup had looked at it to keep it.
    $empty = Join-Path $work 'empty'
    New-Item -ItemType Directory -Force $empty | Out-Null
    New-Item -ItemType Junction -Path "$mine\my link" -Value $empty | Out-Null
    $own = Get-Files $mine
    Assert ((Install-App -Into $by) -eq 0) "an install among $($Names -join ', ')"
    $is = Get-Files $by
    Assert (@($own.Keys | Where-Object { $is[$_] -ne $own[$_] }).Count -eq 0) "32.32 it changes none of the user's own"
    Set-OldVersion $by # Theirs too.
    $was = Get-Files $by
    foreach ($name in @($own.Keys)) { $own[$name] = $was[$name] }
    $hold = [IO.File]::Open("$by\scribobulate.ico", 'Open', 'Read', 'Read')
    try { Assert ((Install-App -Into $by) -ne 0) 'one that fails there' } finally { $hold.Close() }
    if ($Undone) {
        Assert-PutBack $was $by "among them, by $(Split-Path $by -Leaf)" 100
        Assert (@(Select-String "$work\install.log" -SimpleMatch -Pattern 'my link').Count -eq 0) "32.32 nothing of the user's own is kept"
    }
    Assert ((Uninstall-App -From $by) -eq 0) 'an uninstall there'
    $left = Get-Files $mine
    $wrong = @(Compare-Files $own $left)
    Assert ($wrong.Count -eq 0) "32.32 the user's own $($own.Count) files are left, and nothing else ($(($wrong | Select-Object -First 5) -join ', '))"
    (Get-Item "$mine\my link").Delete()
    if ($admin -and (Test-Path $by)) { (Get-Item $by).Delete() }
    Remove-Item $mine -Recurse -Force
}

# A disk of its own that has too little room for the new files. Needs an administrator.
function Assert-FullDiskUndone {
    $disk = Join-Path $work 'full.vhd'
    $mount = Join-Path $work 'full'
    New-Item -ItemType Directory -Force $mount | Out-Null
    $size = [int] ((Get-ChildItem $other -Recurse -File | Measure-Object Length -Sum).Sum / 1MB) # $app is uninstalled by now.
    $attach = "select vdisk file=`"$disk`"`r`nattach vdisk`r`n"
    $script = Join-Path $work 'disk.txt'
    try {
        Set-Content $script -Encoding ascii ("create vdisk file=`"$disk`" maximum=$($size * 2 + 60) type=expandable`r`n" + $attach +
            "create partition primary`r`nformat fs=ntfs quick`r`nassign mount=`"$mount`"")
        & "$env:SystemRoot\System32\diskpart.exe" /s $script | Out-Null
        Assert ($LASTEXITCODE -eq 0) 'a disk of its own'
        $there = Join-Path $mount 'app'
        Assert ((Install-App -Into $there) -eq 0) 'an install there'
        Set-OldVersion $there
        $was = Get-Files $there
        $free = (Get-CimInstance Win32_Volume | Where-Object { $_.Name -eq "$mount\" }).FreeSpace
        $filler = [IO.File]::Create("$mount\filler")
        try { $filler.SetLength($free - $size * 1MB / 2) } finally { $filler.Close() }
        Assert ((Install-App -Into $there) -ne 0) '32.32 it fails on a full disk'
        Assert-PutBack $was $there 'full disk' 1
        Assert ((Invoke-Setup "$there\unins000.exe" "$work\uninstall.log" @()) -eq 0) 'an uninstall there'
        for ($i = 0; $i -lt 100 -and (Test-Path $there); $i++) { Start-Sleep -Milliseconds 200 }
    }
    finally {
        Set-Content $script -Encoding ascii "select vdisk file=`"$disk`"`r`ndetach vdisk"
        & "$env:SystemRoot\System32\diskpart.exe" /s $script | Out-Null
    }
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
    Assert-BusEnded
    Assert ((Get-Content $license -Raw) -notmatch 'not replaced') '32.29 the files are the new ones'

    Assert-FilesReplaced
    Assert-LeftoverRemoved
    Assert-FailureUndone
    Assert-LateFailureTold
    Assert-OneAtATime

    Close-App (Open-App $exe)
    [void] (New-Leftover $other)
    New-Item -ItemType Directory "$app\scribobulate-replaced-files" | Out-Null # without its marker
    $kept = @(Get-ChildItem $other -Recurse -File).Count
    Assert ((Uninstall-App -BusHeld) -eq 0) '32.29 an uninstall right after closing'
    Assert-Waited "$work\uninstall.log"
    Assert-BusEnded
    Assert (-not (Test-Path $app)) '32.29 it leaves nothing, nor what an interrupted Setup left'
    Assert (@(Get-ChildItem $other -Recurse -File).Count -eq $kept) '32.32 a link in that was not followed'

    $away = Open-App (Join-Path $other 'bin\scribobulate.exe')
    Assert ((Install-App) -eq 0) '32.30 an install beside a copy running elsewhere'
    Assert ((Uninstall-App) -eq 0) '32.30 an uninstall beside it'
    Assert (-not (Test-Path $app)) '32.30 it leaves nothing'
    Assert (-not $away.HasExited) '32.30 that copy is still running'

    Assert-UsersFilesKept 'before', 'replaced', 'my notes' -Undone
    Assert-UsersFilesKept 'scribobulate-undo-files', 'scribobulate-replaced-files'

    if ($env:GITHUB_ACTIONS) { Assert-FullDiskUndone }
}
finally {
    $env:XDG_STATE_HOME = $state
    foreach ($p in $started) { if (-not $p.HasExited) { $p.Kill(); $p.WaitForExit() } }
    $code = 0
    foreach ($place in $app, "$work\by", "$work\mine") { if (Test-Path "$place\unins000.exe") { $code = Uninstall-App -From $place } }
    # Removing a folder would empty what a link in it leads to.
    foreach ($link in "$work\mine\my link", "$work\by", "$app\share\link", "$app\scribobulate-undo-files\link") { if (Test-Path $link) { (Get-Item $link).Delete() } }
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
Write-Host 'installer checked: TDD 32.29 to 32.32' -ForegroundColor Green
