; Inno Setup script for building MickyViewSetup.exe (optional Windows installer)
; Compile with: iscc scripts\MickyView.iss

#define MyAppName "MickyView"
#define MyAppVersion "0.1.0"
#define MyAppPublisher "MickyView"
#define MyAppExeName "MickyViewManager.exe"

[Setup]
AppId={{D9FB20E3-7632-4FAF-A3E8-E945CAD9E929}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={localappdata}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=..\installer
OutputBaseFilename=MickyViewSetup-{#MyAppVersion}-x64
SetupIconFile=..\assets\mickyview.ico
Compression=lzma2/ultra64
SolidCompression=yes
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern

[Files]
Source: "..\installer\MickyView.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\installer\pdfium.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\installer\MickyViewManager.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\installer\MickyViewTest.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\installer\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\installer\scripts\*"; DestDir: "{app}\scripts"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"

[Run]
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\install.ps1"" -SkipCacheClear"; Flags: runhidden waituntilterminated
Filename: "{app}\{#MyAppExeName}"; Description: "Launch MickyView Manager"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\uninstall.ps1"""; RunOnceId: "MickyViewUninstall"; Flags: runhidden waituntilterminated

