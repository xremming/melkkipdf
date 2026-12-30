; The Windows installer, which installer.sh compiles with Inno Setup from what
; build-app.sh left in target\MelkkiPDF. Paths are relative to this file.

#ifndef AppVersion
  #error Compile this with installer.sh, which passes the version.
#endif

[Setup]
; What an upgrade finds the installed version by, so it must never change.
AppId=io.github.xremming.MelkkiPDF
AppName=MelkkiPDF
AppVersion={#AppVersion}
AppPublisher=Maximilian Remming
AppPublisherURL=https://github.com/xremming/melkkipdf
AppSupportURL=https://github.com/xremming/melkkipdf/issues
AppUpdatesURL=https://github.com/xremming/melkkipdf/releases/latest
VersionInfoVersion={#AppVersion}
; For the current user alone, which needs no administrator. One can install it
; for everyone by running the installer with /ALLUSERS.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline
DefaultDirName={autopf}\MelkkiPDF
DisableProgramGroupPage=yes
; MuPDF builds for x64 only, which Windows on Arm emulates.
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
ChangesAssociations=yes
SetupIconFile=MelkkiPDF.ico
UninstallDisplayName=MelkkiPDF
UninstallDisplayIcon={app}\melkkipdf.exe
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\..\target
OutputBaseFilename=MelkkiPDF-{#AppVersion}-setup

[Files]
Source: "..\..\target\MelkkiPDF\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\MelkkiPDF"; Filename: "{app}\melkkipdf.exe"

[Registry]
; Lists the viewer under Open With and in the Settings for default apps,
; without taking over as the default for PDFs; the user can still choose it.
; HKA is the current user's part of the registry, or everyone's, by who the
; viewer is installed for.
Root: HKA; Subkey: "Software\Classes\MelkkiPDF.pdf"; ValueType: string; ValueData: "PDF Document"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\MelkkiPDF.pdf\DefaultIcon"; ValueType: string; ValueData: "{app}\melkkipdf.exe,0"
Root: HKA; Subkey: "Software\Classes\MelkkiPDF.pdf\shell\open\command"; ValueType: string; ValueData: """{app}\melkkipdf.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\.pdf\OpenWithProgids"; ValueType: string; ValueName: "MelkkiPDF.pdf"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\MelkkiPDF"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\MelkkiPDF\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "MelkkiPDF"
Root: HKA; Subkey: "Software\MelkkiPDF\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "A fast, minimal PDF viewer"
Root: HKA; Subkey: "Software\MelkkiPDF\Capabilities\FileAssociations"; ValueType: string; ValueName: ".pdf"; ValueData: "MelkkiPDF.pdf"
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "MelkkiPDF"; ValueData: "Software\MelkkiPDF\Capabilities"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\melkkipdf.exe"; Description: "{cm:LaunchProgram,MelkkiPDF}"; Flags: nowait postinstall skipifsilent
