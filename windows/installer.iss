[Setup]
AppId=winsh.terminal
AppName=winsh
AppVersion={#AppVersion}
ArchitecturesAllowed={#InnoArch}
DefaultDirName={localappdata}\Programs\winsh
PrivilegesRequired=lowest
DisableProgramGroupPage=yes
OutputDir=..\dist
OutputBaseFilename=winsh-{#AppVersion}-{#AppArch}-setup
SetupIconFile=winsh.ico
UninstallDisplayIcon={app}\winsh-terminal.exe
Compression=lzma2
SolidCompression=yes

[Files]
Source: "..\target\{#RustTarget}\release\winsh.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\{#RustTarget}\release\winsh-terminal.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\crates\winsh\src\utilities\ls\LICENSE-eza.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "..\crates\winsh-terminal\assets\LICENSE-Nerd-Fonts.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "conpty\LICENSE.txt"; DestDir: "{app}\licenses"; DestName: "LICENSE-ConPTY.txt"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\winsh"; Filename: "{app}\winsh-terminal.exe"; WorkingDir: "{%USERPROFILE}"

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

{ Older terminals registered a verbatim path from the ConPTY process.
  Only repair the exact command belonging to this installation. }
procedure CurStepChanged(CurStep: TSetupStep);
var
  Value, Launcher, Legacy: String;
begin
  if CurStep <> ssPostInstall then exit;
  Launcher := ExpandConstant('{app}\winsh-terminal.exe');
  if Copy(Launcher, 1, 2) = '\\' then
    Legacy := '\\?\UNC\' + Copy(Launcher, 3, Length(Launcher))
  else
    Legacy := '\\?\' + Launcher;
  if RegQueryStringValue(HKCU, RunKey, 'WinshStartup', Value) and
     (CompareText(Value, '"' + Legacy + '" --startup') = 0) then
    RegWriteStringValue(HKCU, RunKey, 'WinshStartup', '"' + Launcher + '" --startup');
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Value: String;
begin
  if CurUninstallStep = usUninstall then begin
    if RegQueryStringValue(HKCU, RunKey, 'WinshStartup', Value) and
       (CompareText(Value, ExpandConstant('"{app}\winsh-terminal.exe" --startup')) = 0) then
      RegDeleteValue(HKCU, RunKey, 'WinshStartup');
  end;
end;
