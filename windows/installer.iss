[Setup]
AppId=winsh.terminal
AppName=winsh
AppPublisher=carterghill
AppPublisherURL=https://github.com/carterghill/winsh
AppVersion={#AppVersion}
VersionInfoDescription=Winsh Setup
VersionInfoProductName=Winsh
VersionInfoVersion={#AppVersion}.0
VersionInfoTextVersion={#AppVersion}
VersionInfoProductVersion={#AppVersion}.0
VersionInfoProductTextVersion={#AppVersion}
ArchitecturesAllowed={#InnoArch}
DefaultDirName={localappdata}\Programs\winsh
PrivilegesRequired=lowest
ChangesEnvironment=yes
ChangesAssociations=yes
#ifdef IntegrationOnly
; Append the new uninstall code to the existing installation. The live
; updater already replaced both executables, which may be in use.
UninstallLogMode=append
CloseApplications=no
RestartApplications=no
#endif
DisableProgramGroupPage=yes
OutputDir=..\dist
OutputBaseFilename=winsh-{#AppVersion}-{#AppArch}-setup
SetupIconFile=winsh.ico
UninstallDisplayIcon={app}\winsh-terminal.exe
Compression=lzma2
SolidCompression=yes

[Tasks]
Name: "explorer"; Description: "Add ""Open in winsh"" to the File Explorer context menu"; Flags: unchecked

[Registry]
; A final dot keeps a drive root's trailing backslash from escaping the closing quote.
#sub ExplorerVerb
Root: HKCU; Subkey: "{#VerbKey}"; Flags: deletekey; Tasks: not explorer
Root: HKCU; Subkey: "{#VerbKey}"; ValueType: string; ValueData: "Open in winsh"; Flags: uninsdeletekey; Tasks: explorer
Root: HKCU; Subkey: "{#VerbKey}"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\winsh-terminal.exe"",0"; Tasks: explorer
Root: HKCU; Subkey: "{#VerbKey}\command"; ValueType: string; ValueData: """{app}\winsh-terminal.exe"" --cwd ""{#FolderArg}\."""; Tasks: explorer
#endsub
#define VerbKey "Software\Classes\Directory\shell\winsh.terminal"
#define FolderArg "%1"
#emit ExplorerVerb
#expr VerbKey = "Software\Classes\Directory\Background\shell\winsh.terminal"
#expr FolderArg = "%V"
#emit ExplorerVerb
#expr VerbKey = "Software\Classes\Drive\shell\winsh.terminal"
#expr FolderArg = "%1"
#emit ExplorerVerb

[Files]
#ifndef IntegrationOnly
Source: "..\target\{#RustTarget}\release\winsh.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\{#RustTarget}\release\winsh-terminal.exe"; DestDir: "{app}"; Flags: ignoreversion
#endif
Source: "..\LICENSE"; DestDir: "{app}\licenses"; DestName: "LICENSE-winsh.txt"; Flags: ignoreversion
Source: "..\crates\winsh\src\utilities\ls\LICENSE-eza.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "..\crates\winsh-terminal\assets\LICENSE-Nerd-Fonts.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "conpty\LICENSE.txt"; DestDir: "{app}\licenses"; DestName: "LICENSE-ConPTY.txt"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\winsh"; Filename: "{app}\winsh-terminal.exe"; WorkingDir: "{%USERPROFILE}"

[UninstallDelete]
; Mapped executables can survive the updater's immediate cleanup.
Type: files; Name: "{app}\.winsh-previous\shell-*.old"
Type: files; Name: "{app}\.winsh-previous\terminal-*.old"
Type: dirifempty; Name: "{app}\.winsh-previous"

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  EnvironmentKey = 'Environment';
  InstallKey = 'Software\winsh';
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\winsh.terminal_is1';

#ifdef IntegrationOnly
{ Never turn a portable copy into a registered installation. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Folder: String;
begin
  Result := '';
  if not RegQueryStringValue(HKCU, UninstallKey, 'InstallLocation', Folder) or
     (CompareText(RemoveBackslashUnlessRoot(Folder), ExpandConstant('{app}')) <> 0) or
     not FileExists(ExpandConstant('{app}\winsh.exe')) or
     not FileExists(ExpandConstant('{app}\winsh-terminal.exe')) then
    Result := 'Cannot refresh an unregistered Winsh installation.';
end;
#endif

function ExpandEnvironmentStrings(Source, Buffer: String; Size: Cardinal): Cardinal;
  external 'ExpandEnvironmentStringsW@kernel32.dll stdcall';

{ Expand variables only for comparison. Preserve the original PATH text and
  registry type, including other programs' expandable entries. }
function SameDirectory(Entry, Folder: String): Boolean;
var
  Buffer: String;
  Size: Cardinal;
begin
  Entry := RemoveQuotes(Trim(Entry));
  if Pos('%', Entry) > 0 then begin
    SetLength(Buffer, 32768);
    Size := ExpandEnvironmentStrings(Entry, Buffer, Length(Buffer));
    if (Size > 0) and (Size <= Length(Buffer)) then
      Entry := Copy(Buffer, 1, Size - 1);
  end;
  StringChangeEx(Entry, '/', '\', True);
  Result := CompareText(RemoveBackslashUnlessRoot(Entry), Folder) = 0;
end;

{ Only remove the literal entry Setup added. Leave differently spelled
  equivalents alone if the user has edited PATH since installation. }
function FindEntry(Value, Folder: String; Exact: Boolean): Integer;
var
  I, First: Integer;
  Quoted: Boolean;
  Entry: String;
begin
  Result := 0;
  First := 1;
  Quoted := False;
  Value := Value + ';';
  for I := 1 to Length(Value) do begin
    if Value[I] = '"' then Quoted := not Quoted;
    if (Value[I] = ';') and not Quoted then begin
      Entry := Copy(Value, First, I - First);
      if (Entry = Folder) or (not Exact and SameDirectory(Entry, Folder)) then begin
        Result := First;
        exit;
      end;
      First := I + 1;
    end;
  end;
end;

function AddToPath(Folder: String): Boolean;
var
  Value: String;
  Exists: Boolean;
begin
  Result := False;
  if Pos(';', Folder) <> 0 then exit;
  Exists := RegValueExists(HKCU, EnvironmentKey, 'Path');
  if Exists and not RegQueryStringValue(HKCU, EnvironmentKey, 'Path', Value) then exit;
  if FindEntry(Value, Folder, False) <> 0 then begin
    Result := True;
    exit;
  end;
  if (Value <> '') and (Copy(Value, Length(Value), 1) <> ';') then
    Value := Value + ';';
  if not RegWriteStringValue(HKCU, InstallKey, 'AddedPath', Folder) then exit;
  if Exists then
    Result := RegWriteStringValue(HKCU, EnvironmentKey, 'Path', Value + Folder)
  else
    Result := RegWriteExpandStringValue(HKCU, EnvironmentKey, 'Path', Folder);
  if not Result then RegDeleteValue(HKCU, InstallKey, 'AddedPath');
end;

procedure RemoveFromPath(Folder: String);
var
  Added, Value: String;
  First: Integer;
begin
  if not RegQueryStringValue(HKCU, InstallKey, 'AddedPath', Added) or
     (CompareText(Added, Folder) <> 0) then exit;
  if RegQueryStringValue(HKCU, EnvironmentKey, 'Path', Value) then begin
    First := FindEntry(Value, Added, True);
    if First > 0 then begin
      if First > 1 then First := First - 1;
      Delete(Value, First, Length(Added) + 1);
      if Value = '' then
        RegDeleteValue(HKCU, EnvironmentKey, 'Path')
      else
        RegWriteStringValue(HKCU, EnvironmentKey, 'Path', Value);
    end;
  end;
  RegDeleteValue(HKCU, InstallKey, 'AddedPath');
  RegDeleteKeyIfEmpty(HKCU, InstallKey);
end;

{ Older terminals registered a verbatim path from the ConPTY process.
  Only repair the exact command belonging to this installation. }
procedure CurStepChanged(CurStep: TSetupStep);
var
  Value, Launcher, Legacy: String;
  PathReady: Boolean;
begin
  if CurStep <> ssPostInstall then exit;
  PathReady := AddToPath(ExpandConstant('{app}'));
  if not PathReady then
    SuppressibleMsgBox(ExpandConstant('Could not add {app} to your PATH. You can still open winsh from the Start menu.'),
      mbError, MB_OK, IDOK);
  Launcher := ExpandConstant('{app}\winsh-terminal.exe');
  if Copy(Launcher, 1, 2) = '\\' then
    Legacy := '\\?\UNC\' + Copy(Launcher, 3, Length(Launcher))
  else
    Legacy := '\\?\' + Launcher;
  if RegQueryStringValue(HKCU, RunKey, 'WinshStartup', Value) and
     (CompareText(Value, '"' + Legacy + '" --startup') = 0) then begin
    if not RegWriteStringValue(HKCU, RunKey, 'WinshStartup', '"' + Launcher + '" --startup') then exit;
  end;
#ifdef SetupRevision
  if PathReady then
    RegWriteStringValue(HKCU, UninstallKey, 'WinshSetupRevision', '{#SetupRevision}');
#endif
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Value: String;
begin
  if CurUninstallStep = usUninstall then begin
    RemoveFromPath(ExpandConstant('{app}'));
    if RegQueryStringValue(HKCU, RunKey, 'WinshStartup', Value) and
       (CompareText(Value, ExpandConstant('"{app}\winsh-terminal.exe" --startup')) = 0) then
      RegDeleteValue(HKCU, RunKey, 'WinshStartup');
  end;
end;
