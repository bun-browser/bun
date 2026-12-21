; Bun — Inno Setup installer.
;
; Build the release bundle first (scripts\build-release.ps1), then compile:
;   ISCC.exe bun.iss
; (or run scripts\build-installer.ps1 which does both).
; The output is a single `BunSetup-<version>.exe` in `scripts\installer\Output`.
;
; Per-user install (no admin prompt), with a dark wizard styled after Bun.

#define AppName "Bun"
#ifndef AppVersion
#define AppVersion "1.0.0"
#endif
#define AppPublisher "Bun"
#define AppExeName "bun.exe"
#ifndef OutputDir
#define OutputDir "Output"
#endif
#define BunDark "#14161f"

[Setup]
AppId={{7F9E6B4A-3D2C-4A1E-9B8D-2E5F4C6A1B0D}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
AppCopyright=© {#AppPublisher}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
; Per-user install by default (no UAC); users can still change the folder.
PrivilegesRequired=lowest
OutputDir={#OutputDir}
OutputBaseFilename=BunSetup-{#AppVersion}
Compression=lzma2/ultra64
SolidCompression=yes
; Let Restart Manager close a running Bun so an upgrade replaces bun.exe,
; then reopen it after the update finishes.
CloseApplications=yes
RestartApplications=yes
; Dark modern wizard matching Bun's matte theme, with dark title bar and no
; bevel lines; page background = Bun's #14161f.
WizardStyle=modern dark hidebevels includetitlebar
WizardBackColor={#BunDark}
WizardImageBackColor={#BunDark}
WizardSmallImageBackColor={#BunDark}
WizardImageFile=bun-wizard.png
WizardSmallImageFile=bun-wizard-small.png
WizardImageStretch=yes
SetupIconFile=..\..\target\bundle\ui\bun.ico
UninstallDisplayIcon={app}\ui\bun.ico
UninstallDisplayName={#AppName}
DisableProgramGroupPage=yes
; Third-party license attribution (Agree to continue).
LicenseFile=..\..\LICENSES.txt
VersionInfoVersion={#AppVersion}.0
VersionInfoProductVersion={#AppVersion}
VersionInfoProductName={#AppName}
VersionInfoCompany={#AppPublisher}
VersionInfoDescription={#AppName} Setup

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
; The release bundle (CEF runtime, UI, filter lists, LICENSES.txt).
Source: "..\..\target\bundle\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
; Match the AppUserModelID the browser process sets, so the taskbar and Task
; Manager group the shortcut with the running Bun window.
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExeName}"; IconFilename: "{app}\ui\bun.ico"; AppUserModelID: "Bun.Browser"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; IconFilename: "{app}\ui\bun.ico"; AppUserModelID: "Bun.Browser"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
