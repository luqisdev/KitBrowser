; KitBW Windows x64 Per-User Installer (Inno Setup 6) — Prerelease
; Uses the same stable AppId as RC2/RC3 so upgrading preserves user profile data seamlessly.

#define MyAppName "KitBW"
#define MyAppVersion "1.0.0-prerelease"
#define MyAppPublisher "KitBW"
#define MyAppExeName "kitbw.exe"
#define MyAppId "{{8F3B7D92-4C1E-4A6B-9E25-7C04A8D31F62}"
#define MyPayloadDir "..\release\kitbw-win-x64-prerelease"

[Setup]
AppId={#MyAppId}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={localappdata}\Programs\KitBW
DefaultGroupName={#MyAppName}
DisableWelcomePage=no
DisableDirPage=auto
DisableProgramGroupPage=yes
DisableReadyPage=yes
AllowNoIcons=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\release
OutputBaseFilename=KitBW-Setup-x64-prerelease
SetupIconFile=..\assets\brand\kitbw.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
WizardStyle=modern
WizardImageFile=wizard_side.bmp
WizardSmallImageFile=wizard_small.bmp
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
CloseApplicationsFilter={#MyAppExeName}
RestartApplications=no
VersionInfoVersion=1.0.0.0
VersionInfoProductName={#MyAppName}
VersionInfoDescription={#MyAppName} Setup (Windows x64 Prerelease)

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Messages]
WelcomeLabel1=Welcome to KitBW Setup
WelcomeLabel2=This wizard installs KitBW {#MyAppVersion} for your Windows account — no administrator rights required.%n%nYour existing browsing data (bookmarks, history, downloads, and settings) is stored separately in:%n%LOCALAPPDATA%\kitbw\User Data%n%nand is preserved across upgrades and uninstalls.
FinishedHeadingLabel=KitBW is ready
FinishedLabelNoIcons=KitBW {#MyAppVersion} has been installed on your computer.
FinishedLabel=KitBW {#MyAppVersion} has been installed on your computer. You can launch it from the Start menu at any time.

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Files]
Source: "{#MyPayloadDir}\kitbw.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyPayloadDir}\WebView2Loader.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyPayloadDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\{#MyAppName}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; Comment: "Launch KitBW browser"
Name: "{userdesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; Tasks: desktopicon; Comment: "Launch KitBW browser"

[Registry]
; Per-user HTTP/HTTPS browser registration (Windows Default Apps)
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "KitBW"; ValueData: "Software\Clients\StartMenuInternet\KitBW\Capabilities"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\KitBW"; ValueType: string; ValueName: ""; ValueData: "KitBW"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\KitBW\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "KitBW"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\KitBW\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Lightweight native Win32 and WebView2 browser"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\KitBW\Capabilities\URLAssociations"; ValueType: string; ValueName: "http"; ValueData: "KitBW.URL"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\KitBW\Capabilities\URLAssociations"; ValueType: string; ValueName: "https"; ValueData: "KitBW.URL"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\KitBW\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"""
Root: HKCU; Subkey: "Software\Classes\KitBW.URL"; ValueType: string; ValueName: ""; ValueData: "KitBW URL"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\KitBW.URL"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\KitBW.URL\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#MyAppExeName},0"
Root: HKCU; Subkey: "Software\Classes\KitBW.URL\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" ""%1"""

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "&Launch {#MyAppName}"; WorkingDir: "{app}"; Flags: nowait postinstall skipifsilent

[Code]
const
  WebView2ClientGuid = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  WebView2DownloadUrl = 'https://go.microsoft.com/fwlink/p/?LinkId=2124703';

function HasWebView2Version(RootKey: Integer; SubKey: String): Boolean;
var
  Ver: String;
begin
  Result := RegQueryStringValue(RootKey, SubKey, 'pv', Ver) and (Ver <> '') and (Ver <> '0.0.0.0');
end;

function IsWebView2RuntimeInstalled(): Boolean;
begin
  Result :=
    HasWebView2Version(HKLM, 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\' + WebView2ClientGuid) or
    HasWebView2Version(HKLM, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\' + WebView2ClientGuid) or
    HasWebView2Version(HKCU, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\' + WebView2ClientGuid);
end;

function InitializeSetup(): Boolean;
var
  ErrorCode: Integer;
begin
  Result := True;
  if not IsWebView2RuntimeInstalled() then
  begin
    if WizardSilent() then
      Exit;
    if MsgBox(
      'KitBW requires the Microsoft Edge WebView2 Runtime (Evergreen) to display web pages.' + #13#10 + #13#10 +
      'It was not detected on this system. Open Microsoft''s official download page now?' + #13#10 +
      '(You can still continue installing KitBW and install the Runtime afterwards.)',
      mbConfirmation, MB_YESNO) = IDYES then
    begin
      ShellExec('open', WebView2DownloadUrl, '', '', SW_SHOWNORMAL, ewNoWait, ErrorCode);
    end;
  end;
end;

procedure InitializeWizard();
begin
  WizardForm.Color := $181312;
  WizardForm.Font.Color := $F6F0EE;
  WizardForm.MainPanel.Color := $241C1A;
  WizardForm.WelcomePage.Color := $181312;
  WizardForm.InnerPage.Color := $181312;
  WizardForm.FinishedPage.Color := $181312;
  WizardForm.WelcomeLabel1.Font.Color := $F6F0EE;
  WizardForm.WelcomeLabel2.Font.Color := $BFA5A5;
  WizardForm.PageNameLabel.Font.Color := $F6F0EE;
  WizardForm.PageDescriptionLabel.Font.Color := $BFA5A5;
  WizardForm.FinishedHeadingLabel.Font.Color := $F6F0EE;
  WizardForm.FinishedLabel.Font.Color := $BFA5A5;
end;
