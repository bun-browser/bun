; Bam — Inno Setup installer.
;
; Build the release bundle first (scripts\build-release.ps1), then compile:
;   ISCC.exe bam.iss
; The output is a single `BamSetup-<version>.exe` in `scripts\installer\Output`.
;
; Per-user install by default (no admin prompt), with an optional admin
; override for machine-wide installs.

#define AppName "Bam"
#define AppVersion "0.1"
#define AppPublisher "Bam"
#define AppExeName "bam.exe"

[Setup]
AppId={{7F9E6B4A-3D2C-4A1E-9B8D-2E5F4C6A1B0D}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
; Per-user install by default; let the user opt into an admin install if they
; explicitly want it machine-wide.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=Output
OutputBaseFilename=BamSetup-{#AppVersion}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; The window/taskbar icon ships inside the bundle under ui\.
SetupIconFile=..\..\target\bundle\ui\bam.ico
UninstallDisplayIcon={app}\ui\bam.ico
UninstallDisplayName={#AppName}
; Inno generates a complete uninstaller from these entries automatically.
DisableProgramGroupPage=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Additional shortcuts:"

[Files]
; The entire portable bundle (CEF runtime, UI, filter lists, LICENSES.txt).
Source: "..\..\target\bundle\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExeName}"; IconFilename: "{app}\ui\bam.ico"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; IconFilename: "{app}\ui\bam.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "Run {#AppName}"; Flags: nowait postinstall skipifsilent
