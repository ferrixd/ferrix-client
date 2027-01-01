; The installer for Windows. `cargo xtask package windows` calls it with
; /DVersion, /DTree (the files) and /DOut (where the installer goes).

[Setup]
AppId={{6E1B5C0A-7F0D-4C55-9C43-0B7E5E3D5F21}
AppName=Ferrix
AppVersion={#Version}
AppPublisher=ferrixd contributors
AppPublisherURL=https://github.com/ferrixd/ferrix-client
DefaultDirName={autopf}\Ferrix
DisableProgramGroupPage=yes
; For this person only, without an administrator. The person can choose.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir={#Out}
OutputBaseFilename=ferrix-{#Version}-windows-x86_64-setup
SetupIconFile=ferrix.ico
UninstallDisplayIcon={app}\ferrix.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesAssociations=yes
CloseApplications=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Tree}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\Ferrix"; Filename: "{app}\ferrix.exe"; AppUserModelID: "chat.ferrix.Ferrix"
Name: "{autodesktop}\Ferrix"; Filename: "{app}\ferrix.exe"; AppUserModelID: "chat.ferrix.Ferrix"; Tasks: desktopicon

; Offers Ferrix for irc:// links. Windows asks the person which program to use.
[Registry]
Root: HKA; Subkey: "Software\Classes\Ferrix.irc"; ValueType: string; ValueData: "IRC"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Ferrix.irc"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Ferrix.irc\DefaultIcon"; ValueType: string; ValueData: "{app}\ferrix.exe,0"
Root: HKA; Subkey: "Software\Classes\Ferrix.irc\shell\open\command"; ValueType: string; ValueData: """{app}\ferrix.exe"" ""%1"""
Root: HKA; Subkey: "Software\Ferrix"; Flags: uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Ferrix\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Ferrix"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Ferrix\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Chat on IRC"
Root: HKA; Subkey: "Software\Ferrix\Capabilities\URLAssociations"; ValueType: string; ValueName: "irc"; ValueData: "Ferrix.irc"
Root: HKA; Subkey: "Software\Ferrix\Capabilities\URLAssociations"; ValueType: string; ValueName: "ircs"; ValueData: "Ferrix.irc"
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Ferrix"; ValueData: "Software\Ferrix\Capabilities"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\ferrix.exe"; Description: "{cm:LaunchProgram,Ferrix}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; What Ferrix itself may have set: starting with Windows.
Filename: "{sys}\reg.exe"; Parameters: "delete HKCU\Software\Microsoft\Windows\CurrentVersion\Run /v Ferrix /f"; Flags: runhidden; RunOnceId: "Autostart"
