; Scribobulate -- putting the old version back when Setup fails, included by scribobulate.iss.
;
; Setup's own undo takes away the files that are new, but does not bring back those it has
; replaced: an app of old and new files, which may not start. So before anything is copied
; every file of ours gets a second name (a hard link) in a folder in {app}. Setup replaces a
; file by a new one and never writes into the old, which lives on under that name. That costs
; no time, and room for both versions while Setup runs. The one exception, measured with
; Inno Setup 6.7.3, is its own list for the uninstaller, unins000.dat: it is written in
; place, so it is copied. verify-installer.ps1 checks on every run that it is still the only
; one. The uninstaller, unins000.exe, is copied as well: under a second name it could not be
; deleted while it runs, and would be all an uninstall leaves. When Setup fails or is
; cancelled each file that Setup began to replace goes back, and no other: below {app}\share,
; say, may lie a file of the user's own, saved while Setup ran. When it succeeds the folder
; is removed.
;
; TOLD, NOT PUT BACK: shortcuts, file associations and the uninstall entry. Setup writes them
; after the last file, and if it fails then, its own undo removes them although they were
; there before. They are missed and named, and the reader is asked to install again. So is
; a file that cannot go back.
;
; THE NAMES GO INTO A LIST in the folder of kept files, which then stays, since most runs of
; Setup write no log. One for all users must not write one in the temporary folder, where the
; user could have prepared a link to somewhere else; {app} is the administrator's. A Setup that
; fails as well adds to the list of the one before; one that succeeds removes it.
;
; NOT COVERED:
;   - Setup being killed, or the power going. What it kept is removed by the next Setup, and
;     if that one fails, it goes back to the mixture it found;
;   - a disk without hard links (FAT): nothing is kept, and the log says so;
;   - a link inside the installation, to a file or a folder, and a file that Windows stores
;     in a special way, deduplicated for instance, which looks like one: they are left out,
;     and the log names each. {app} itself may be a link.
;
; A FOLDER IS OURS ONLY IF IT SAYS SO. {app} may be a folder with the user's own things in
; it, whatever their names. So a folder that Setup makes there for itself holds a marker
; file, written first and removed last, and one without the marker is never touched, unless
; it is empty: Setup leaves such a one when it is cut off between the two steps.

; What [Files] puts into {app} itself, each name between two bars, in small letters.
#define UndoNames "|scribobulate.ico|"
#define UndoFind
#define UndoMore
#sub UndoAddName
  #if FindGetFileName(UndoFind) != "." && FindGetFileName(UndoFind) != ".."
    #expr UndoNames = UndoNames + LowerCase(FindGetFileName(UndoFind)) + "|"
  #endif
#endsub
#for {UndoFind = UndoMore = FindFirst(StageDir + "\*", faAnyFile); UndoMore; UndoMore = FindNext(UndoFind)} UndoAddName
#expr FindClose(UndoFind)
#if Pos("|bin|", UndoNames) == 0
  #error The staged tree has no bin folder; nothing would be put back after a failure.
#endif

[Code]
const
  UNDO_REPARSE_POINT = $400;
  UNDO_READ_ATTRIBUTES = $80;
  UNDO_SHARE_ALL = 7;
  UNDO_OPEN_EXISTING = 3;
  UNDO_INVALID_HANDLE = -1;
  { MOVEFILE_REPLACE_EXISTING and MOVEFILE_WRITE_THROUGH. }
  UNDO_MOVE = 9;
  { How long one file, and all together, may be held by a virus scanner. }
  UNDO_TRIES = 25;
  UNDO_ALL_TRIES = 150;
  UNDO_MARKER = 'made-by-scribobulate-setup.txt';
  UNDO_LIST = 'not-put-back.txt';

type
  { BY_HANDLE_FILE_INFORMATION. }
  TUndoFile = record
    Attributes: Cardinal;
    Created, Accessed, Written: TFileTime;
    Volume, SizeHigh, SizeLow, Links, IndexHigh, IndexLow: Cardinal;
  end;

var
  UndoKept: Boolean;    { the old files are kept, and Setup has not succeeded }
  UndoUnkept: Boolean;  { they are being replaced and could not be kept }
  UndoDir: String;
  UndoTries: Integer;
  UndoBack: Integer;
  UndoTouched: TStringList; { the files Setup began to replace }
  UndoEntries: TStringList; { the shortcuts and registry entries that were there }
  UndoLost: TArrayOfString; { what could not be put back }

function UndoLink(NewName, Existing: String; Attributes: Cardinal): BOOL;
  external 'CreateHardLinkW@kernel32.dll stdcall';
function UndoMove(Existing, NewName: String; Flags: Cardinal): BOOL;
  external 'MoveFileExW@kernel32.dll stdcall';
function UndoCreateFile(Name: String; Access, Share, Security, Disposition, Flags: Cardinal;
  Template: THandle): THandle;
  external 'CreateFileW@kernel32.dll stdcall';
function UndoFileInfo(H: THandle; var Info: TUndoFile): BOOL;
  external 'GetFileInformationByHandle@kernel32.dll stdcall';
function UndoCloseHandle(H: THandle): BOOL;
  external 'CloseHandle@kernel32.dll stdcall';
function UndoAttributes(Name: String): Cardinal;
  external 'GetFileAttributesW@kernel32.dll stdcall';

function UndoIsLink(const Path: String): Boolean;
var
  Found: Cardinal;
begin
  Found := UndoAttributes(Path);
  Result := (Found <> $FFFFFFFF) and (Found and UNDO_REPARSE_POINT <> 0);
end;

function UndoFolder: String;
begin
  Result := UndoDir + '\scribobulate-undo-files';
end;

{ Is Folder one that Setup made for itself? Neither a link nor what it leads to is. }
function OwnFolderIs(const Folder: String): Boolean;
begin
  Result := DirExists(Folder) and not UndoIsLink(Folder) and
            FileExists(Folder + '\' + UNDO_MARKER);
end;

{ Remove Folder if it is empty and no link. Windows removes no folder that holds anything. }
function OwnFolderRemoveEmpty(const Folder: String): Boolean;
begin
  Result := DirExists(Folder) and not UndoIsLink(Folder) and RemoveDir(Folder);
end;

{ Make a folder of our own, which must not be there. }
function OwnFolderMake(const Folder: String): Boolean;
begin
  Result := CreateDir(Folder);
  if not Result then exit;
  Result := SaveStringToFile(Folder + '\' + UNDO_MARKER,
              'The Scribobulate installer made this folder and removes it.' + #13#10, False);
  if Result then exit;
  Log('Cannot write in ' + Folder);
  DeleteFile(Folder + '\' + UNDO_MARKER);
  OwnFolderRemoveEmpty(Folder);
end;

{ Remove a folder of our own, its marker last, so that what cannot go now is still ours the
  next time. DelTree removes a link and not what it leads to, which verify-installer.ps1
  checks. An empty one without the marker goes too. False when something of it is left, or
  when it is not ours. }
function OwnFolderRemove(const Folder: String): Boolean;
var
  F: TFindRec;
  Left: Boolean;
begin
  Result := False;
  if not OwnFolderIs(Folder) then begin
    Result := OwnFolderRemoveEmpty(Folder);
    exit;
  end;
  Left := False;
  if FindFirst(Folder + '\*', F) then
    try
      repeat
        if (F.Name <> '.') and (F.Name <> '..') and (CompareText(F.Name, UNDO_MARKER) <> 0) then
          if not DelTree(Folder + '\' + F.Name, F.Attributes and FILE_ATTRIBUTE_DIRECTORY <> 0,
                         True, True) then Left := True;
      until not FindNext(F);
    finally
      FindClose(F);
    end;
  if Left then exit;
  DeleteFile(Folder + '\' + UNDO_MARKER);
  Result := RemoveDir(Folder);
end;

{ Called by the uninstaller before it removes anything, when it has taken its turn. }
procedure UndoForget;
begin
  UndoDir := RemoveBackslashUnlessRoot(ExpandConstant('{app}'));
  OwnFolderRemove(UndoFolder);
end;

{ Is this file, in the installation's own folder, the uninstaller or its list? }
function UndoIsUninstaller(const Name: String): Boolean;
var
  Extension: String;
begin
  Extension := Lowercase(ExtractFileExt(Name));
  Result := (Length(Name) = 12) and (CompareText(Copy(Name, 1, 5), 'unins') = 0) and
            (StrToIntDef('1' + Copy(Name, 6, 3), 0) >= 1000) and
            ((Extension = '.dat') or (Extension = '.exe'));
end;

{ Does Setup install Name into the installation's own folder? }
function UndoIsInstalled(const Name: String): Boolean;
begin
  Result := UndoIsUninstaller(Name) or (Pos('|' + Lowercase(Name) + '|', '{#UndoNames}') > 0);
end;

{ BeforeInstall of every entry of [Files]: Setup is about to write this file. }
procedure UndoNote;
begin
  if UndoTouched = nil then begin
    UndoTouched := TStringList.Create;
    UndoTouched.Sorted := True;
  end;
  UndoTouched.Add(ExpandConstant(CurrentFilename));
end;

procedure UndoLose(const What: String);
var
  I: Integer;
begin
  Log('Undo: COULD NOT put back ' + What);
  for I := 0 to GetArrayLength(UndoLost) - 1 do
    if UndoLost[I] = What then exit;
  SetArrayLength(UndoLost, GetArrayLength(UndoLost) + 1);
  UndoLost[GetArrayLength(UndoLost) - 1] := What;
end;

procedure UndoFindKey(Found: TStringList; const Key: String);
begin
  if RegKeyExists(HKEY_AUTO, Key) then Found.Add('the registry key ' + Key);
end;

procedure UndoFindDefault(Found: TStringList; const Extension: String);
var
  Opener: String;
begin
  if RegQueryStringValue(HKEY_AUTO, 'Software\Classes\' + Extension, '', Opener) and
     (Opener = 'Scribobulate.Document') then
    Found.Add('Scribobulate as the default app for ' + Extension + ' files');
end;

{ Windows gives no path for a desktop or Start menu folder that was moved to where it cannot
  be reached, a network share for instance, and ExpandConstant then raises. A shortcut there
  counts as not there: raised here, it would stop every install and update. }
procedure UndoFindShortcut(Found: TStringList; const Path: String);
var
  Shortcut: String;
begin
  try
    Shortcut := ExpandConstant(Path);
  except
    Log('Undo: no such folder now: ' + Path);
    exit;
  end;
  if FileExists(Shortcut) then Found.Add('the shortcut ' + Shortcut);
end;

{ What [Icons], [Registry] and Setup itself make besides files, as far as it is there now. }
function UndoFindEntries: TStringList;
var
  Id: String;
begin
  Result := TStringList.Create;
  Id := '{#SetupSetting("AppId")}'; { begins with a doubled brace }
  UndoFindKey(Result, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\' +
                      Copy(Id, 2, Length(Id)) + '_is1');
  UndoFindKey(Result, 'Software\Classes\Scribobulate.Document');
  UndoFindKey(Result, 'Software\Scribobulate\Capabilities');
  UndoFindDefault(Result, '.md');
  UndoFindDefault(Result, '.markdown');
  UndoFindShortcut(Result, '{group}\{#AppName}.lnk');
  UndoFindShortcut(Result, '{group}\Uninstall {#AppName}.lnk');
  UndoFindShortcut(Result, '{autodesktop}\{#AppName}.lnk');
end;

{ Give every file of From that Setup may replace a second name in Into, which is there.
  False at the first that cannot have one. }
function UndoKeep(const From, Into: String): Boolean;
var
  F: TFindRec;
begin
  Result := True;
  if not FindFirst(From + '\*', F) then exit;
  try
    repeat
      if (F.Name = '.') or (F.Name = '..') or
         ((From = UndoDir) and not UndoIsInstalled(F.Name)) then continue;
      if F.Attributes and UNDO_REPARSE_POINT <> 0 then begin
        Log('Undo: a link, or stored like one, and NOT kept: ' + From + '\' + F.Name);
        continue;
      end;
      if F.Attributes and FILE_ATTRIBUTE_DIRECTORY <> 0 then
        Result := CreateDir(Into + '\' + F.Name) and
                  UndoKeep(From + '\' + F.Name, Into + '\' + F.Name)
      else begin
        if (From = UndoDir) and UndoIsUninstaller(F.Name) then
          Result := CopyFile(From + '\' + F.Name, Into + '\' + F.Name, True)
        else
          Result := UndoLink(Into + '\' + F.Name, From + '\' + F.Name, 0);
        if not Result then
          Log('Undo: no second name for ' + From + '\' + F.Name + ', error ' +
              IntToStr(DLLGetLastError));
      end;
    until not Result or not FindNext(F);
  finally
    FindClose(F);
  end;
end;

{ Write the list, in a folder made for it if there is none. False if it could not be. }
function UndoWriteList: Boolean;
begin
  Result := (OwnFolderIs(UndoFolder) or OwnFolderMake(UndoFolder)) and
            SaveStringsToUTF8File(UndoFolder + '\' + UNDO_LIST, UndoLost, False);
end;

{ Called last by PrepareToInstall in scribobulate.iss: nothing has been copied, no other
  Setup of ours is at work, and none of our files is in use. Never a reason not to install. }
procedure UndoPrepare;
begin
  UndoKept := False;
  UndoDir := RemoveBackslashUnlessRoot(ExpandConstant('{app}'));
  { What a Setup before this one could not put back is still missing. }
  SetArrayLength(UndoLost, 0);
  if OwnFolderIs(UndoFolder) then
    LoadStringsFromFile(UndoFolder + '\' + UNDO_LIST, UndoLost);
  UndoUnkept := FileExists(UndoDir + '\bin\{#AppExeName}');
  if (UndoAttributes(UndoFolder) <> $FFFFFFFF) and not OwnFolderRemove(UndoFolder) then begin
    Log('Undo: ' + UndoFolder + ' is not ours or cannot be removed; a failure will not be undone');
    exit;
  end;
  { A first installation has nothing to go back to. }
  if not UndoUnkept then exit;
  UndoKept := OwnFolderMake(UndoFolder) and UndoKeep(UndoDir, UndoFolder);
  UndoUnkept := not UndoKept;
  if UndoKept then begin
    UndoEntries := UndoFindEntries;
    Log('Undo: the installed files are kept until this has succeeded');
  end else begin
    Log('Undo: the installed files cannot be kept; a failure will not be undone');
    OwnFolderRemove(UndoFolder);
  end;
  { Now already, for a Setup that is killed. }
  if GetArrayLength(UndoLost) > 0 then UndoWriteList;
end;

{ What identifies the file behind Path, or an empty text without one. }
function UndoIdentity(const Path: String): String;
var
  H: THandle;
  Info: TUndoFile;
begin
  Result := '';
  H := UndoCreateFile(Path, UNDO_READ_ATTRIBUTES, UNDO_SHARE_ALL, 0, UNDO_OPEN_EXISTING, 0, 0);
  if H = THandle(UNDO_INVALID_HANDLE) then exit;
  if UndoFileInfo(H, Info) then
    Result := IntToStr(Info.Volume) + '.' + IntToStr(Info.IndexHigh) + '.' + IntToStr(Info.IndexLow);
  UndoCloseHandle(H);
end;

{ Put one file back, unless it is still the one that was there. }
procedure UndoFile(const Kept, Path: String);
var
  Tries: Integer;
  Error: Integer;
begin
  if UndoIdentity(Kept) = UndoIdentity(Path) then exit;
  Tries := 0;
  while not UndoMove(Kept, Path, UNDO_MOVE) do begin
    Error := DLLGetLastError;
    Tries := Tries + 1;
    UndoTries := UndoTries + 1;
    if (Tries >= UNDO_TRIES) or (UndoTries >= UNDO_ALL_TRIES) then begin
      UndoLose(Path + ', error ' + IntToStr(Error));
      exit;
    end;
    Sleep(200);
  end;
  Log('Undo: put back ' + Path);
  UndoBack := UndoBack + 1;
end;

{ Did Setup begin to replace the file Name of Folder? Its own two are in no entry of [Files]. }
function UndoIsTouched(const Folder, Name: String): Boolean;
begin
  Result := ((Folder = UndoDir) and UndoIsUninstaller(Name)) or
            ((UndoTouched <> nil) and (UndoTouched.IndexOf(Folder + '\' + Name) >= 0));
end;

procedure UndoAll(const Kept, Into: String);
var
  F: TFindRec;
begin
  { The installation's folder itself may be a link; the user chose it. }
  if UndoIsLink(Kept) or ((Into <> UndoDir) and UndoIsLink(Into)) or
     not ForceDirectories(Into) then begin
    UndoLose('anything in ' + Into);
    exit;
  end;
  if not FindFirst(Kept + '\*', F) then exit;
  try
    repeat
      if (F.Name = '.') or (F.Name = '..') or
         (F.Attributes and UNDO_REPARSE_POINT <> 0) or
         ((Into = UndoDir) and (F.Name = UNDO_MARKER)) then continue;
      if F.Attributes and FILE_ATTRIBUTE_DIRECTORY <> 0 then
        UndoAll(Kept + '\' + F.Name, Into + '\' + F.Name)
      else if UndoIsTouched(Into, F.Name) then
        UndoFile(Kept + '\' + F.Name, Into + '\' + F.Name);
    until not FindNext(F);
  finally
    FindClose(F);
  end;
end;

<event('CurStepChanged')>
procedure UndoCurStepChanged(CurStep: TSetupStep);
begin
  { Every file is in place. Before the update mode starts the new copy. }
  if CurStep = ssPostInstall then UndoUnkept := False;
  if (CurStep <> ssPostInstall) or
     (not UndoKept and (GetArrayLength(UndoLost) = 0)) then exit;
  UndoKept := False;
  SetArrayLength(UndoLost, 0);
  if not OwnFolderRemove(UndoFolder) then Log('Undo: something is left in ' + UndoFolder);
end;

{ Setup is ending without having succeeded, and has done its own undo. Before the update
  mode starts the old copy again. }
<event('DeinitializeSetup')>
procedure UndoDeinitializeSetup;
var
  Told: String;
  Now: TStringList;
  I: Integer;
begin
  if not UndoKept and (GetArrayLength(UndoLost) = 0) then exit;
  if UndoKept then begin
    UndoKept := False;
    UndoAll(UndoFolder, UndoDir);
    Now := UndoFindEntries;
    for I := 0 to UndoEntries.Count - 1 do
      if Now.IndexOf(UndoEntries[I]) < 0 then UndoLose(UndoEntries[I]);
  end;
  Log('Undo: ' + IntToStr(UndoBack) + ' files put back, ' +
      IntToStr(GetArrayLength(UndoLost)) + ' things not');
  if GetArrayLength(UndoLost) = 0 then begin
    OwnFolderRemove(UndoFolder);
    exit;
  end;
  Told := 'Scribobulate could not be installed, and some of the version you had could not be ' +
          'put back: files, shortcuts or file associations.' + #13#10 + #13#10 +
          'Please install Scribobulate again. Your documents and settings are not affected.';
  if UndoWriteList then
    Told := Told + #13#10 + #13#10 + 'What is missing is listed in ' + UndoFolder + '\' + UNDO_LIST;
  { An update runs silently, but somebody asked for it. Other silent runs are not asked. }
  if ExpandConstant('{param:SCRIBUPDATE|}') <> '' then
    MsgBox(Told, mbError, MB_OK)
  else
    SuppressibleMsgBox(Told, mbError, MB_OK, IDOK);
end;
