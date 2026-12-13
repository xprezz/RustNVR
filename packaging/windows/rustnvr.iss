; RustNVR Windows installer (Inno Setup 6).
; Invoked by scripts/package-windows.ps1 with:
;   /DMyAppVersion=<version>
;   /DMyAppNumericVersion=<X.Y.Z.0>
;   /DStageDir=<staging folder>
;   /DOutDir=<output folder>
;   /DOutBaseFilename=rustnvr-<version>-windows-x86_64-setup

#ifndef MyAppVersion
  #define MyAppVersion "0.0.0"
#endif
#ifndef MyAppNumericVersion
  #define MyAppNumericVersion "0.0.0.0"
#endif

[Setup]
AppId={{8F6C2B7E-4B19-4C86-9E6A-9D5E6A8E4B21}
AppName=RustNVR
AppVersion={#MyAppVersion}
AppVerName=RustNVR {#MyAppVersion}
AppPublisher=RustNVR
AppPublisherURL=https://github.com/Guiyomee/RustNVR
AppSupportURL=https://github.com/Guiyomee/RustNVR/issues
VersionInfoVersion={#MyAppNumericVersion}
DefaultDirName={autopf}\RustNVR
DefaultGroupName=RustNVR
AllowNoIcons=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
OutputDir={#OutDir}
OutputBaseFilename={#OutBaseFilename}
LicenseFile={#StageDir}\LICENSE
UninstallDisplayName=RustNVR
UninstallDisplayIcon={app}\rustnvr.exe

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "french"; MessagesFile: "compiler:Languages\French.isl"

[Files]
Source: "{#StageDir}\rustnvr.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\Start-RustNVR.cmd"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\config.example.toml"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\LICENSE-libopus"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\web\*"; DestDir: "{app}\web"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\RustNVR"; Filename: "{app}\Start-RustNVR.cmd"; WorkingDir: "{app}"
Name: "{group}\RustNVR Web Interface"; Filename: "http://127.0.0.1:8080"
Name: "{group}\RustNVR Configuration Folder"; Filename: "{localappdata}\RustNVR"
Name: "{group}\{cm:UninstallProgram,RustNVR}"; Filename: "{uninstallexe}"

[Run]
Filename: "{app}\Start-RustNVR.cmd"; Description: "{cm:LaunchProgram,RustNVR}"; Flags: nowait postinstall skipifsilent shellexec
