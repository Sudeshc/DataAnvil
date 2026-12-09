; Copyright (c) 2026 Sudesh
; SPDX-License-Identifier: MIT
;
; Inno Setup Installer Script for DataAnvil — Universal Database Studio
; Build with: iscc /DMyAppVersion=1.0.0 installer\DataAnvil.iss

#ifndef MyAppVersion
  #define MyAppVersion "1.2.1"
#endif

[Setup]
AppId={{8C9E4F2A-7B1D-4E83-A1C9-6F20B4D3E100}
AppName=DataAnvil
AppVersion={#MyAppVersion}
AppVerName=DataAnvil {#MyAppVersion}
AppPublisher=Sudesh
AppPublisherURL=https://github.com/Sudeshc/DataAnvil
AppSupportURL=https://github.com/Sudeshc/DataAnvil/issues
AppUpdatesURL=https://github.com/Sudeshc/DataAnvil/releases
DefaultDirName={autopf}\DataAnvil
DefaultGroupName=DataAnvil
AllowNoIcons=yes
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=DataAnvil-v{#MyAppVersion}-windows-x64-setup
SetupIconFile=..\assets\data_anvil.ico
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\data_anvil.exe

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\target\release\data_anvil.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\DataAnvil"; Filename: "{app}\data_anvil.exe"
Name: "{group}\Uninstall DataAnvil"; Filename: "{uninstallexe}"
Name: "{autodesktop}\DataAnvil"; Filename: "{app}\data_anvil.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\data_anvil.exe"; Description: "{cm:LaunchProgram,DataAnvil}"; Flags: nowait postinstall skipifsilent
