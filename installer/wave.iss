; Wave installer — build with:  ISCC installer\wave.iss   (after: cargo build --release)
#define AppName "Wave"
#define AppVersion "0.1.0"

[Setup]
AppId={{7B1F6A52-3C0E-4C8B-9E55-0A1B2C3D4E5F}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=Wave
DefaultDirName={autopf}\Wave
DefaultGroupName=Wave
UninstallDisplayIcon={app}\wave.exe
SetupIconFile=..\assets\wave.ico
OutputDir=..\dist
OutputBaseFilename=Wave-Setup-{#AppVersion}
Compression=lzma2
SolidCompression=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
ChangesAssociations=yes

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"

[Files]
Source: "..\target\release\wave.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Wave"; Filename: "{app}\wave.exe"
Name: "{autodesktop}\Wave"; Filename: "{app}\wave.exe"; Tasks: desktopicon

[Registry]
; --- Make Wave appear in Windows' "Default apps" list (HKA = per-user for a normal install) ---
; Document / URL handler classes
Root: HKA; Subkey: "Software\Classes\WaveHTML"; ValueType: string; ValueData: "Wave HTML Document"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\WaveHTML\DefaultIcon"; ValueType: string; ValueData: "{app}\wave.exe,0"
Root: HKA; Subkey: "Software\Classes\WaveHTML\shell\open\command"; ValueType: string; ValueData: """{app}\wave.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\WaveURL"; ValueType: string; ValueData: "Wave URL"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\WaveURL"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\WaveURL\DefaultIcon"; ValueType: string; ValueData: "{app}\wave.exe,0"
Root: HKA; Subkey: "Software\Classes\WaveURL\shell\open\command"; ValueType: string; ValueData: """{app}\wave.exe"" ""%1"""
; Browser registration
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Wave"; ValueType: string; ValueData: "Wave"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Wave\DefaultIcon"; ValueType: string; ValueData: "{app}\wave.exe,0"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Wave\shell\open\command"; ValueType: string; ValueData: """{app}\wave.exe"""
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Wave\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Wave"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Wave\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Wave, a fast browser built in Rust"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Wave\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\wave.exe,0"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Wave\Capabilities\URLAssociations"; ValueType: string; ValueName: "http"; ValueData: "WaveURL"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Wave\Capabilities\URLAssociations"; ValueType: string; ValueName: "https"; ValueData: "WaveURL"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Wave\Capabilities\FileAssociations"; ValueType: string; ValueName: ".htm"; ValueData: "WaveHTML"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Wave\Capabilities\FileAssociations"; ValueType: string; ValueName: ".html"; ValueData: "WaveHTML"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Wave\Capabilities\FileAssociations"; ValueType: string; ValueName: ".xhtml"; ValueData: "WaveHTML"
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Wave"; ValueData: "Software\Clients\StartMenuInternet\Wave\Capabilities"; Flags: uninsdeletevalue

[Run]
; Windows 11 does not let apps set themselves as default; this opens the page where you choose Wave.
Filename: "ms-settings:defaultapps"; Description: "Choose Wave as my default browser"; Flags: shellexec postinstall skipifsilent unchecked
Filename: "{app}\wave.exe"; Description: "Launch Wave"; Flags: nowait postinstall skipifsilent
