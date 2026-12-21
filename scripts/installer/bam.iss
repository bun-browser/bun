; Bam — Inno Setup installer.
;
; Build the release bundle first (scripts\build-release.ps1), then compile:
;   ISCC.exe bam.iss
; (or run scripts\build-installer.ps1 which does both).
; The output is a single `BamSetup-<version>.exe` in `scripts\installer\Output`.
;
; Per-user install (no admin prompt), with a dark wizard styled after Bam.

#define AppName "Bam"
#ifndef AppVersion
#define AppVersion "0.1.0"
#endif
#define AppPublisher "Bam"
#define AppExeName "bam.exe"
#ifndef OutputDir
#define OutputDir "Output"
#endif
#define BamDark "#14161f"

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
OutputBaseFilename=BamSetup-{#AppVersion}
Compression=lzma2/ultra64
SolidCompression=yes
; Let Restart Manager close a running Bam so an upgrade replaces bam.exe,
; then reopen it after the update finishes.
CloseApplications=yes
RestartApplications=yes
; Dark modern wizard matching Bam's matte theme, with dark title bar and no
; bevel lines; page background = Bam's #14161f.
WizardStyle=modern dark hidebevels includetitlebar
WizardBackColor={#BamDark}
WizardImageBackColor={#BamDark}
WizardSmallImageBackColor={#BamDark}
WizardImageFile=bam-wizard.png
WizardSmallImageFile=bam-wizard-small.png
WizardImageStretch=yes
SetupIconFile=..\..\target\bundle\ui\bam.ico
UninstallDisplayIcon={app}\ui\bam.ico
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
; Manager group the shortcut with the running Bam window.
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExeName}"; IconFilename: "{app}\ui\bam.ico"; AppUserModelID: "Bam.Browser"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; IconFilename: "{app}\ui\bam.ico"; AppUserModelID: "Bam.Browser"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
