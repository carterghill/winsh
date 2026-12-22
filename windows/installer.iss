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
