; Scribobulate -- the installer's update mode, included by scribobulate.iss.
;
; "Update and Restart": the session manager (scrib-manager.exe) starts Setup, Setup waits
; for that process to quit, installs with only a progress window, and starts Scribobulate
; again. The other half is updater/src/platform/win32/update.rs, which builds the command
; line and the three events.
;
; OFF UNLESS /SCRIBUPDATE IS GIVEN. Every function here returns at once without it, so an
; ordinary install is unchanged.
;
; FOR ALL USERS it is started with /ALLUSERS by the ordinary copy, and Inno Setup itself
; then asks for approval and starts a second, elevated Setup, which runs everything here.
; The first one stays, as the user who asked, and starts Scribobulate when told to
; (ExecAsOriginalUser). So the approval comes before the ready event, and is the only one:
; the runtime's installer is started from a Setup that is elevated already.
;
; EVERY SWITCH IS HOSTILE: anyone can start Setup. What holds, whatever is passed:
;   - only {app}\bin\scribobulate.exe is ever started, where {app} is the folder the
;     uninstall entry names, never one a switch names; for all users that entry is one
;     only an administrator can write;
;   - an elevated Setup never starts it elevated: it refuses before anything else unless
;     it installs for all users and there is a first Setup to ask, or it was told to start
;     nothing;
;   - the only text passed on is an instance name of ASCII letters, digits, spaces, hyphens
;     and underscores, quoted on the command line it is put on;
;   - nothing changes unless the process named was that installation's program or session
;     manager, created at the exact time given (a reused pid has another), and it ended
;     with exit code 0 uncancelled.
;
;   /SCRIBUPDATE=1         update mode
;   /SCRIBPID=n            the process to wait for
;   /SCRIBSTARTED=n        its creation FILETIME, in decimal
;   /SCRIBWAIT=seconds     how long to wait for it, 1 to 3600
;   /SCRIBINSTANCE=name    the instance to start again; absent for the default one
;   /SCRIBNOSTART=1        start nothing, and say in a message how the update ended
;
; THE LAST IS FOR A SESSION MANAGER THAT RUNS AS ADMINISTRATOR. Its Setup is elevated from the
; beginning, so there is no ordinary user to start Scribobulate as. Once the manager has quit
; for it, or has gone some other way, that Setup never ends without a word, since nothing
; else would tell the user. It refuses to install as for one user where the entry for all
; users is of the folder that manager runs from: any program of the user's could have written
; the user's own entry, and with it where an elevated Setup puts its shortcuts.

[Code]
const
  UPD_SYNCHRONIZE = $00100000;
  UPD_QUERY_LIMITED = $00001000;
  UPD_EVENT_MODIFY = $0002;
  UPD_GENERIC_READ = $80000000;
  UPD_GENERIC_WRITE = $40000000;
  UPD_SHARE_READ = 1;
  UPD_SHARE_ALL = 7;
  UPD_OPEN_EXISTING = 3;
  UPD_SHARING_VIOLATION = 32;
  UPD_REPARSE_POINT = $400;
  UPD_INVALID_HANDLE = -1;
  UPD_ACCESS_DENIED = 5;
  UPD_TOKEN_ADJUST = $0020;
  UPD_ANY_PROCESS = $FFFFFFFF;
  UPD_PRIVILEGE_ENABLED = 2;
  { How long a file may stay in use before it is swapped: GLib's session bus, started from
    our folder, ends by itself about three seconds after its last client. }
  UPD_SETTLE_MS = 10000;

type
  TUpdHandles = array[0..1] of THandle;
  { TOKEN_PRIVILEGES holding one. }
  TUpdPrivilege = record
    Count, LuidLow, LuidHigh, Attributes: Cardinal;
  end;

var
  UpdMode: Boolean;      { /SCRIBUPDATE was given }
  UpdNoStart: Boolean;   { /SCRIBNOSTART was given }
  UpdTellsRefusal: Boolean; { a refusal is told, if there is nobody left to hear of it }
  UpdOwesStart: Boolean; { the old copy has quit for us, so one must be started, or with
                           /SCRIBNOSTART the user told }
  UpdAsked: THandle;     { the process that waits for this Setup, once it is known }
  UpdInstalling: Boolean;
  UpdDir: String;        { the installation, from the registry }
  UpdInstance: String;
  UpdReason: String;     { why it failed, one of the words update.rs lists }
  UpdMutex: THandle;     { our turn: the name for the uninstall entry }
  UpdFolderMutex: THandle; { and the one for the folder }

function UpdOpenProcess(Access: Cardinal; Inherit: BOOL; Pid: Cardinal): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function UpdOpenToken(Process: THandle; Access: Cardinal; var Token: THandle): BOOL;
  external 'OpenProcessToken@advapi32.dll stdcall';
function UpdAllowForeground(Pid: Cardinal): BOOL;
  external 'AllowSetForegroundWindow@user32.dll stdcall';
function UpdForegroundWindow: HWND;
  external 'GetForegroundWindow@user32.dll stdcall';
function UpdIsWindow(Wnd: Longint): BOOL;
  external 'IsWindow@user32.dll stdcall';
function UpdWindowProcess(Wnd: HWND; var Pid: Cardinal): Cardinal;
  external 'GetWindowThreadProcessId@user32.dll stdcall';
function UpdCurrentProcessId: Cardinal;
  external 'GetCurrentProcessId@kernel32.dll stdcall';
function UpdCurrentProcess: THandle;
  external 'GetCurrentProcess@kernel32.dll stdcall';
function UpdLookupPrivilege(System: Cardinal; Name: String; var Privilege: Int64): BOOL;
  external 'LookupPrivilegeValueW@advapi32.dll stdcall';
function UpdAdjustPrivileges(Token: THandle; DisableAll: BOOL; var New: TUpdPrivilege;
  Size, Old, OldSize: Cardinal): BOOL;
  external 'AdjustTokenPrivileges@advapi32.dll stdcall';
function UpdGetProcessTimes(H: THandle; var Created, Ended, Kernel, User: TFileTime): BOOL;
  external 'GetProcessTimes@kernel32.dll stdcall';
function UpdImageName(H: THandle; Flags: Cardinal; Name: String; var Size: Cardinal): BOOL;
  external 'QueryFullProcessImageNameW@kernel32.dll stdcall';
function UpdGetExitCode(H: THandle; var Code: Cardinal): BOOL;
  external 'GetExitCodeProcess@kernel32.dll stdcall';
function UpdOpenEvent(Access: Cardinal; Inherit: BOOL; Name: String): THandle;
  external 'OpenEventW@kernel32.dll stdcall';
function UpdSetEvent(H: THandle): BOOL;
  external 'SetEvent@kernel32.dll stdcall';
function UpdWaitTwo(Count: Cardinal; var Handles: TUpdHandles; All: BOOL; Ms: Cardinal): Cardinal;
  external 'WaitForMultipleObjects@kernel32.dll stdcall';
function UpdWaitOne(H: THandle; Ms: Cardinal): Cardinal;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function UpdCreateMutex(Attributes: Cardinal; Own: BOOL; Name: String): THandle;
  external 'CreateMutexW@kernel32.dll stdcall';
function UpdReleaseMutex(H: THandle): BOOL;
  external 'ReleaseMutex@kernel32.dll stdcall';
function UpdCreateFile(Name: String; Access, Share, Attributes, Disposition, Flags: Cardinal;
  Template: THandle): THandle;
  external 'CreateFileW@kernel32.dll stdcall';
function UpdCloseHandle(H: THandle): BOOL;
  external 'CloseHandle@kernel32.dll stdcall';
function UpdReplaceFile(Target, NewFile, Backup: String; Flags, Exclude, Reserved: Cardinal): BOOL;
  external 'ReplaceFileW@kernel32.dll stdcall';

{ Record why an update failed; the first reason stands. Harmless in an ordinary install. }
procedure UpdFail(const Reason: String);
begin
  if UpdReason = '' then UpdReason := Reason;
end;

{ A switch's value as a whole number from 1 to Max in its one canonical spelling, or 0. }
function UpdNumber(const Switch: String; Max: Integer): Integer;
var
  Raw: String;
begin
  Raw := ExpandConstant('{param:' + Switch + '|}');
  Result := StrToIntDef(Raw, 0);
  if (Result < 1) or (Result > Max) or (IntToStr(Result) <> Raw) then Result := 0;
end;

{ The rule of sessions/src/name.rs: 3 to 32 ASCII letters, digits, spaces, hyphens and
  underscores, a letter or digit first and no space last. }
function UpdInstanceIsValid(const Name: String): Boolean;
var
  I: Integer;
  C: Char;
begin
  Result := False;
  if (Length(Name) < 3) or (Length(Name) > 32) then exit;
  for I := 1 to Length(Name) do begin
    C := Name[I];
    if not (((C >= 'A') and (C <= 'Z')) or ((C >= 'a') and (C <= 'z')) or
            ((C >= '0') and (C <= '9')) or
            ((I > 1) and ((C = ' ') or (C = '-') or (C = '_')))) then exit;
  end;
  if Name[Length(Name)] = ' ' then exit;
  Result := True;
end;

function UpdKey: String;
begin
  Result := 'Software\Microsoft\Windows\CurrentVersion\Uninstall\' +
            '{7C4B9F2E-3A61-4D58-9E17-6B0D2F8A5C43}_is1';
end;

function UpdExe: String;
begin
  Result := UpdDir + '\bin\{#AppExeName}';
end;

{ Where the files go that another copy has open. One of our own folders (undo.iss). }
function UpdAsideFolder: String;
begin
  Result := UpdDir + '\scribobulate-replaced-files';
end;

{ Turn this process's debug privilege on or off. }
procedure UpdDebugPrivilege(const Enable: Boolean);
var
  Token: THandle;
  Luid: Int64;
  New: TUpdPrivilege;
begin
  if not UpdOpenToken(UpdCurrentProcess, UPD_TOKEN_ADJUST, Token) then exit;
  if UpdLookupPrivilege(0, 'SeDebugPrivilege', Luid) then begin
    New.Count := 1;
    New.LuidLow := Luid and $FFFFFFFF;
    New.LuidHigh := (Luid div 65536) div 65536;
    if Enable then New.Attributes := UPD_PRIVILEGE_ENABLED else New.Attributes := 0;
    UpdAdjustPrivileges(Token, False, New, 16, 0, 0);
  end;
  UpdCloseHandle(Token);
end;

{ Open the process to wait for, with the least that needs. A standard user may have
  approved with an administrator's account, and that account may not open another user's
  process; only then is the privilege that allows it used, for this one call. }
function UpdOpenCopy(Pid: Integer): THandle;
begin
  Result := UpdOpenProcess(UPD_SYNCHRONIZE or UPD_QUERY_LIMITED, False, Pid);
  if (Result = 0) and (DLLGetLastError = UPD_ACCESS_DENIED) and IsAdminInstallMode then begin
    UpdDebugPrivilege(True);
    Result := UpdOpenProcess(UPD_SYNCHRONIZE or UPD_QUERY_LIMITED, False, Pid);
    UpdDebugPrivilege(False);
  end;
end;

{ Is Image one of our programs, in the installation in Dir? }
function UpdIsOurProgram(const Image, Dir: String): Boolean;
begin
  { The session manager starts an update; a copy that stayed open through another copy's
    update runs from where that put it. }
  Result := (CompareText(Image, Dir + '\bin\{#AppExeName}') = 0) or
            (CompareText(Image, Dir + '\bin\{#ManagerExeName}') = 0) or
            (Pos(Lowercase(Dir + '\scribobulate-replaced-files\'), Lowercase(Image)) = 1);
end;

{ The program process H runs, or nothing. }
function UpdImageOf(H: THandle): String;
var
  Size: Cardinal;
begin
  Size := 32767;
  SetLength(Result, Size);
  if UpdImageName(H, 0, Result, Size) then SetLength(Result, Size) else Result := '';
end;

{ Would this Setup install as for one user what is there for all? }
function UpdMistakesWhose(H: THandle): Boolean;
var
  Dir: String;
begin
  Result := not IsAdminInstallMode and
            RegQueryStringValue(HKEY_LOCAL_MACHINE, UpdKey, 'InstallLocation', Dir) and
            (Dir <> '') and UpdIsOurProgram(UpdImageOf(H), RemoveBackslashUnlessRoot(Dir));
end;

{ Is process H the copy we were told of: our program, created at Started? }
function UpdIsOurCopy(H: THandle; const Started: String): Boolean;
var
  Created, Ended, Kernel, User: TFileTime;
  Ticks: Int64;
begin
  Result := False;
  if not UpdGetProcessTimes(H, Created, Ended, Kernel, User) then exit;
  Ticks := Created.dwHighDateTime;
  Ticks := Ticks * 65536 * 65536 + Created.dwLowDateTime;
  if IntToStr(Ticks) <> Started then exit;
  Result := UpdIsOurProgram(UpdImageOf(H), UpdDir);
end;

{ Is this version, or a newer one, already completely installed? The program file and the
  uninstall entry must both say so: Setup writes the entry last, so after an install cut
  short they disagree. }
function UpdAlreadyInstalled: Boolean;
var
  Mine, OnDisk, Entry: Int64;
  Shown: String;
begin
  Result := StrToVersion('{#AppVersion}', Mine) and
            GetPackedVersion(UpdExe, OnDisk) and
            RegQueryStringValue(HKEY_AUTO, UpdKey, 'DisplayVersion', Shown) and
            StrToVersion(Shown, Entry) and
            (ComparePackedVersion(OnDisk, Mine) >= 0) and
            (ComparePackedVersion(Entry, Mine) >= 0);
end;

{ Stay until the new copy's window has come to the front. With this window gone first,
  nothing of ours would be in front for the half second the copy takes to open one, and
  what then comes forward (the desktop, another program) could keep it. }
procedure UpdHandOverFront;
var
  Tries: Integer;
  Pid: Cardinal;
begin
  UpdAllowForeground(UPD_ANY_PROCESS);
  for Tries := 1 to 200 do begin
    UpdWindowProcess(UpdForegroundWindow, Pid);
    if (Pid <> 0) and (Pid <> UpdCurrentProcessId) then break;
    Sleep(50);
  end;
  Log('Update: the front went to process ' + IntToStr(Pid) + ' after ' + IntToStr(Tries * 50) + ' ms');
end;

procedure UpdGiveName(var Mutex: THandle);
begin
  if Mutex = 0 then exit;
  UpdReleaseMutex(Mutex);
  UpdCloseHandle(Mutex);
  Mutex := 0;
end;

{ Let other Setups have their turn (UpdTakeTurn). }
procedure UpdEndTurn;
begin
  UpdGiveName(UpdFolderMutex);
  UpdGiveName(UpdMutex);
end;

{ Say how the update ended, where nothing is started that could. MsgBox, since
  /SUPPRESSMSGBOXES is given and silences the other. }
procedure UpdTell(const Reason: String);
var
  Why, Left: String;
begin
  Log('Update: starting nothing, as told');
  if Reason = '' then begin
    MsgBox('Scribobulate has been updated to version {#AppVersion}.' + #13#10 + #13#10 +
           'You can open it again now.', mbInformation, MB_OK);
    exit;
  end;
  { undo.iss has said so already, and that the version before is not whole. }
  if GetArrayLength(UndoLost) > 0 then exit;
  if Reason = 'in-use' then
    Why := ' Some of its files were in use.'
  else if Reason = 'runtime' then
    Why := ' A part of Windows that it needs could not be installed.';
  { Nor does it say to open anything: the sessions are still there when the manager alone
    has gone. }
  if UndoUnkept then
    Left := 'Some files of the version you had may have been replaced. Please install ' +
            'Scribobulate again. Your documents and settings are not affected.'
  else
    Left := 'The version you had is still installed, and you can go on using it.';
  MsgBox('Scribobulate could not be updated.' + Why + #13#10 + #13#10 + Left, mbError, MB_OK);
end;

{ Start the copy that is there. The arguments are built only from a validated instance name
  and one of our own fixed words. }
procedure UpdStart(const Reason: String);
var
  Args: String;
  Code: Integer;
begin
  UpdOwesStart := False;
  UpdEndTurn;
  if UpdNoStart then begin
    UpdTell(Reason);
    exit;
  end;
  if UpdInstance <> '' then Args := '--instance "' + UpdInstance + '"';
  if Reason <> '' then Args := Trim(Args + ' --update-failed=' + Reason);
  Log('Update: starting ' + UpdExe + ' ' + Args);
  if not ExecAsOriginalUser(UpdExe, Args, UpdDir + '\bin', SW_SHOWNORMAL, ewNoWait, Code) then
    Log('Update: it did not start: ' + SysErrorMessage(Code))
  else
    UpdHandOverFront;
end;

{ The command line Setup was given, for counting /SPAWNWND in. In GetCmdTail, since Inno
  Setup leaves that switch out of ParamStr, and with the quotes taken out, since quotes may
  stand anywhere in a spelling of it. }
function UpdSwitches: String;
begin
  Result := Uppercase(GetCmdTail);
  StringChangeEx(Result, '"', '', True);
end;

{ May a Setup told to start nothing go on? Only an elevated one that no ordinary Setup came
  before. }
function UpdStartsNothing: Boolean;
begin
  Result := IsAdmin and (Pos('/SPAWNWND=', UpdSwitches) = 0);
end;

{ Would the new copy be started as the user who asked, not elevated? An elevated Setup
  needs the first, ordinary one for that, whose window /SPAWNWND names; without it Inno
  Setup starts programs itself. In an installation for one user nothing elevated belongs:
  its folder is named by a key that user can write. A forged window gains nothing, since
  the program behind it is only asked to start something as itself. More than one of the
  switch is refused: the one checked here need not be the one Inno Setup goes by. They are
  counted with the slash and the equals sign, which no session's name can hold. }
function UpdStartsAsTheUser: Boolean;
var
  Switches: String;
  First: Integer;
  Wnd: Longint;
begin
  Result := IsAdmin = IsAdminInstallMode;
  if Result and IsAdmin then begin
    Switches := UpdSwitches;
    First := Pos('/SPAWNWND=', Switches);
    Delete(Switches, 1, First);
    Wnd := StrToIntDef(ExpandConstant('{param:SPAWNWND|}'), 0);
    Result := False;
    if (First > 0) and (Pos('/SPAWNWND=', Switches) = 0) and (Wnd <> 0) then
      Result := UpdIsWindow(Wnd);
  end;
end;

{ Take the name Name, seen from every session, or say at once that another program has it. }
function UpdTakeName(const Name: String; var Mutex: THandle): Boolean;
var
  Outcome: Cardinal;
begin
  Result := False;
  Mutex := UpdCreateMutex(0, False, 'Global\com.extollit.scribobulate.update.installing' + Name);
  if Mutex = 0 then exit;
  Outcome := UpdWaitOne(Mutex, 0);
  Result := (Outcome = 0) or (Outcome = $80); { ours, or abandoned to us }
  if not Result then begin
    UpdCloseHandle(Mutex);
    Mutex := 0;
  end;
end;

{ Become the only Setup at work on this installation, in Folder, or say at once that there is
  another. That takes two names, seen from every session, since one user can be logged on in
  two. One is for the uninstall entry, whichever folder it goes with; an installation of a
  user's own has the user's name in it, in small letters, since two logons may have spelled
  it differently. The other is for the folder, which one for a single user and one for all may
  share: a digest of its path, since a name can hold no backslash. A folder reached by two
  paths, through a link, counts as two. Any program could take a name first and so prevent
  updates, but not delay one: this never waits. Windows frees both when Setup ends, however
  it does. }
function UpdTakeTurn(const Folder: String): Boolean;
var
  User, Path: String;
begin
  if not IsAdminInstallMode then User := '.' + AnsiLowercase(GetUserNameString);
  Path := AnsiLowercase(RemoveBackslashUnlessRoot(Folder));
  Result := UpdTakeName(User, UpdMutex) and
            UpdTakeName('.in.' + GetSHA256OfUnicodeString(Path), UpdFolderMutex);
  if not Result then UpdEndTurn;
end;

{ Wait for the copy that started us. True only when it quit normally and was not cancelled;
  until then nothing has been changed and nothing is shown. }
function UpdWaitForQuit: Boolean;
var
  Pid, Limit: Integer;
  Started, Names: String;
  Handles: TUpdHandles;
  Ready, Busy, Self: THandle;
  Outcome, Code: Cardinal;
begin
  Result := False;
  Pid := UpdNumber('SCRIBPID', 2147483647);
  Limit := UpdNumber('SCRIBWAIT', 3600);
  Started := ExpandConstant('{param:SCRIBSTARTED|}');
  UpdInstance := ExpandConstant('{param:SCRIBINSTANCE|}');
  if (Pid = 0) or (Limit = 0) or
     ((UpdInstance <> '') and not UpdInstanceIsValid(UpdInstance)) then begin
    Log('Update: refused, a switch is malformed');
    exit;
  end;
  if not WizardSilent then begin
    Log('Update: refused, not a silent run');
    exit;
  end;
  if UpdNoStart then begin
    if not UpdStartsNothing then begin
      Log('Update: refused, only an elevated Setup may start nothing');
      exit;
    end;
  end else if not UpdStartsAsTheUser then begin
    Log('Update: refused, this Setup could only start Scribobulate elevated');
    exit;
  end;
  { Before the first refusal that has something to say. None is its own: the process that
    asked is gone when it cannot be opened. }
  UpdAsked := UpdOpenCopy(Pid);
  UpdTellsRefusal := UpdNoStart;
  if not RegQueryStringValue(HKEY_AUTO, UpdKey, 'InstallLocation', UpdDir) or
     (UpdDir = '') then begin
    Log('Update: refused, there is no such installation');
    exit;
  end;
  UpdDir := RemoveBackslashUnlessRoot(UpdDir);

  Handles[1] := UpdAsked;
  if Handles[1] = 0 then begin
    Log('Update: refused, no such process');
    exit;
  end;
  if not UpdIsOurCopy(Handles[1], Started) then begin
    Log('Update: refused, the process is not the installed copy');
    exit;
  end;
  if UpdNoStart and UpdMistakesWhose(Handles[1]) then begin
    Log('Update: refused, that copy is installed for all users');
    exit;
  end;
  { Started is now known to be the decimal number we formatted ourselves. }
  Names := 'Local\com.extollit.scribobulate.update.' + IntToStr(Pid) + '.' + Started;
  Handles[0] := UpdOpenEvent(UPD_SYNCHRONIZE, False, Names + '.cancel');
  Ready := UpdOpenEvent(UPD_EVENT_MODIFY, False, Names + '.ready');
  if (Handles[0] = 0) or (Ready = 0) then begin
    Log('Update: refused, that copy is not waiting for an update');
    exit;
  end;
  { Setup goes on reading its own file while it installs. The old copy holds it against
    replacement; take that over before saying we are ready. Released when Setup exits. }
  Self := UpdCreateFile(ExpandConstant('{srcexe}'), UPD_GENERIC_READ, UPD_SHARE_READ, 0,
                        UPD_OPEN_EXISTING, 0, 0);
  if Self = THandle(UPD_INVALID_HANDLE) then begin
    Log('Update: refused, the installer file could not be held');
    exit;
  end;
  if not UpdTakeTurn(UpdDir) then begin
    Log('Update: refused, another update of this installation is under way');
    Busy := UpdOpenEvent(UPD_EVENT_MODIFY, False, Names + '.busy');
    UpdSetEvent(Busy);
    exit;
  end;
  UpdSetEvent(Ready);
  UpdCloseHandle(Ready);
  Log('Update: waiting for the running copy to quit');

  { Cancel is first, so it wins when both are signalled. }
  Outcome := UpdWaitTwo(2, Handles, False, Limit * 1000);
  if Outcome <> 1 then begin
    Log('Update: not installing, cancelled or not quit in time (' + IntToStr(Outcome) + ')');
    exit;
  end;
  if not UpdGetExitCode(Handles[1], Code) then Code := 1;
  if Code <> 0 then begin
    Log('Update: not installing, that copy did not quit normally');
    exit;
  end;
  { Kept open, so the pid cannot be reused while Setup runs. }
  Result := True;
end;

<event('InitializeSetup')>
function UpdInitializeSetup: Boolean;
begin
  Result := True;
  if ExpandConstant('{param:SCRIBUPDATE|}') = '' then exit;
  Result := False;
  if ExpandConstant('{param:SCRIBUPDATE|}') <> '1' then exit;
  UpdMode := True;
  UpdNoStart := ExpandConstant('{param:SCRIBNOSTART|}') <> '';
  if UpdNoStart and (ExpandConstant('{param:SCRIBNOSTART|}') <> '1') then exit;
  if not UpdWaitForQuit then begin
    { It hears of a refusal itself while it is there. }
    if UpdTellsRefusal and ((UpdAsked = 0) or (UpdWaitOne(UpdAsked, 0) = 0)) then
      UpdStart('failed');
    exit;
  end;
  UpdOwesStart := True;

  if UpdAlreadyInstalled then begin
    Log('Update: this version is already installed');
    UpdStart('');
    exit;
  end;
  Result := True;
end;

{ Is Path held open so that Setup could not replace it? }
function UpdInUse(const Path: String): Boolean;
var
  H: THandle;
begin
  H := UpdCreateFile(Path, UPD_GENERIC_WRITE, UPD_SHARE_ALL, 0, UPD_OPEN_EXISTING, 0, 0);
  Result := (H = THandle(UPD_INVALID_HANDLE)) and (DLLGetLastError = UPD_SHARING_VIOLATION);
  if H <> THandle(UPD_INVALID_HANDLE) then UpdCloseHandle(H);
end;

{ Add to Found every file under Dir that Setup may replace and that is in use. What else
  lies in the installation's own folder is the user's, or one of our own folders (undo.iss).
  Links are not followed. }
procedure UpdFindInUse(const Dir: String; Found: TStringList);
var
  F: TFindRec;
begin
  if not FindFirst(Dir + '\*', F) then exit;
  try
    repeat
      if (F.Name = '.') or (F.Name = '..') or
         (F.Attributes and UPD_REPARSE_POINT <> 0) or
         ((Dir = UpdDir) and not UndoIsInstalled(F.Name)) then continue;
      if F.Attributes and FILE_ATTRIBUTE_DIRECTORY <> 0 then
        UpdFindInUse(Dir + '\' + F.Name, Found)
      else if UpdInUse(Dir + '\' + F.Name) then
        Found.Add(Dir + '\' + F.Name);
    until not FindNext(F);
  finally
    FindClose(F);
  end;
end;

{ `is-XXXXXXXXXX.tmp`, capitals and digits: Setup's name for a file it is still writing. Ten
  of them, read off files that Inno Setup 6.7.3 left behind; five in older releases. }
function UpdIsSetupTemp(const Name: String): Boolean;
var
  I: Integer;
begin
  Result := False;
  if (Length(Name) < 12) or (Length(Name) > 17) then exit;
  if (Copy(Name, 1, 3) <> 'is-') or (Copy(Name, Length(Name) - 3, 4) <> '.tmp') then exit;
  for I := 4 to Length(Name) - 4 do
    if not (((Name[I] >= 'A') and (Name[I] <= 'Z')) or
            ((Name[I] >= '0') and (Name[I] <= '9'))) then exit;
  Result := True;
end;

{ Remove those files under Dir. The user may have folders of their own beside ours in the
  installation's folder; those are not looked into. }
procedure UpdRemoveTemps(const Dir: String);
var
  F: TFindRec;
begin
  if not FindFirst(Dir + '\*', F) then exit;
  try
    repeat
      if (F.Name = '.') or (F.Name = '..') or
         (F.Attributes and UPD_REPARSE_POINT <> 0) then continue;
      if F.Attributes and FILE_ATTRIBUTE_DIRECTORY <> 0 then begin
        if (Dir <> UpdDir) or UndoIsInstalled(F.Name) then
          UpdRemoveTemps(Dir + '\' + F.Name);
      end else if UpdIsSetupTemp(F.Name) then
        DeleteFile(Dir + '\' + F.Name);
    until not FindNext(F);
  finally
    FindClose(F);
  end;
end;

{ Remove what earlier updates left. A file still open in some copy stays for a later run. }
procedure UpdTidy;
begin
  OwnFolderRemove(UpdAsideFolder);
  UpdRemoveTemps(UpdDir);
end;

{ Called by the uninstaller before it removes anything, when it has taken its turn. }
procedure UpdForget;
begin
  UpdDir := RemoveBackslashUnlessRoot(ExpandConstant('{app}'));
  OwnFolderRemove(UpdAsideFolder);
end;

{ Free Path's name, leaving a working file under it: copies share the old file with the
  copy that has it open, and Setup then replaces the copy. Copied first and swapped in one
  call, so being cut off part way leaves a whole file behind but for an instant.

  Set aside in the folder Aside UNDER ITS OWN NAME: a program that runs from there goes by
  the name of that file, and one that no longer looked like Scribobulate would count as
  ended, so that the next copy to start took up its unsaved text (TDD 22.14; ScrAP-379).
  The check is owner_is_live in src/window/swaprecovery.rs. }
function UpdSwap(const Path, Aside: String): Boolean;
var
  Old: String;
begin
  Result := False;
  Old := Aside + '\' + ExtractFileName(Path);
  if not ForceDirectories(Aside) or not CopyFile(Path, Aside + '.new', True) then
    Log('Update: could not read ' + Path)
  else if UpdReplaceFile(Path, Aside + '.new', Old, 0, 0, 0) then
    Result := True
  else
    Log('Update: could not swap ' + Path + ', error ' + IntToStr(DLLGetLastError));
  if not Result then begin
    if not FileExists(Path) then RenameFile(Old, Path);
  end;
end;

{ Leave nothing in use under a name Setup will write: wait for it, or swap it when another
  copy of Scribobulate is open. The whole folder is looked at BEFORE anything is installed:
  a file found in use half way stops Setup with some files new and some old. }
function UpdFreeFiles: Boolean;
var
  Found: TStringList;
  Waited, I, N: Integer;
  Aside: String;
begin
  Result := True;
  Found := TStringList.Create;
  try
    Waited := 0;
    while True do begin
      Found.Clear;
      UpdFindInUse(UpdDir, Found);
      if Found.Count = 0 then exit;
      if UpdInUse(UpdExe) or (Waited >= UPD_SETTLE_MS) then break;
      Sleep(200);
      Waited := Waited + 200;
    end;
    if not OwnFolderIs(UpdAsideFolder) and not OwnFolderMake(UpdAsideFolder) then begin
      Log('Update: ' + UpdAsideFolder + ' is not ours or cannot be made');
      Result := False;
      exit;
    end;
    N := 0;
    repeat
      N := N + 1;
      Aside := UpdAsideFolder + '\' + IntToStr(N);
    until not DirExists(Aside);
    if not ForceDirectories(Aside) then begin
      Result := False;
      exit;
    end;
    Log('Update: swapping ' + IntToStr(Found.Count) + ' files in use');
    for I := 0 to Found.Count - 1 do
      if not UpdSwap(Found[I], Aside + '\' + IntToStr(I)) then Result := False;
  finally
    Found.Free;
  end;
end;

{ Ask the session manager to end. It outlives the last window by a moment. It heeds this
  only while no session is open: one watching sessions of a copy that runs from elsewhere
  stays, as they would be left without updates. Its event is there only while one runs. }
procedure UpdAskManagerToLeave;
var
  Event: THandle;
begin
  Event := UpdOpenEvent(UPD_EVENT_MODIFY, False, '{#LeaveEvent}');
  if Event = 0 then exit;
  Log('Asking the session manager to end');
  UpdSetEvent(Event);
  UpdCloseHandle(Event);
end;

{ Called by PrepareToInstall in scribobulate.iss, after the runtime check. }
function UpdPrepare: String;
begin
  Result := '';
  if not UpdMode then exit;
  if CompareText(RemoveBackslashUnlessRoot(ExpandConstant('{app}')), UpdDir) <> 0 then begin
    UpdFail('failed');
    Result := 'The update was started for another folder.';
    exit;
  end;
  UpdAskManagerToLeave;
  UpdTidy;
  if not UpdFreeFiles then begin
    UpdFail('in-use');
    Result := 'Files of Scribobulate are in use.';
  end;
end;

<event('CurStepChanged')>
procedure UpdCurStepChanged(CurStep: TSetupStep);
begin
  if not UpdMode then exit;
  if CurStep = ssInstall then UpdInstalling := True;
  if CurStep = ssPostInstall then begin
    { Again: a copy opened meanwhile may have started the old one. }
    UpdAskManagerToLeave;
    UpdTidy;
    { Here and not at the end: the progress window is still up, and in front. }
    UpdStart('');
  end;
end;

<event('DeinitializeSetup')>
procedure UpdDeinitializeSetup;
begin
  if not UpdOwesStart then exit;
  if UpdInstalling then UpdFail('in-use') else UpdFail('failed');
  UpdStart(UpdReason);
end;
