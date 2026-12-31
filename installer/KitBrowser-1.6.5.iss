; KitBrowser Windows x64 Per-User Installer (Inno Setup 6) â€” 1.6.5 Release
; Uses the same stable AppId and profile location as prior releases so upgrading preserves user data seamlessly.

#define MyAppName "KitBrowser"
#define MyAppVersion "1.6.5"
#define MyAppPublisher "KitBrowser"
#define MyAppExeName "kitbw.exe"
#define MyAppId "{{8F3B7D92-4C1E-4A6B-9E25-7C04A8D31F62}"
#define MyPayloadDir "..\release\kitbrowser-win-x64-1.6.5"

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
OutputBaseFilename=KitBrowser-Setup-x64-1.6.5
SetupIconFile=..\assets\brand\kitbw.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
LicenseFile=..\LICENSE
WizardStyle=modern
WizardImageFile=wizard_side.bmp
WizardSmallImageFile=wizard_small.bmp
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
CloseApplicationsFilter={#MyAppExeName}
RestartApplications=no
VersionInfoVersion=1.6.5.0
VersionInfoProductName={#MyAppName}
VersionInfoDescription={#MyAppName} Setup (Windows x64)

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Messages]
WelcomeLabel1=Welcome to KitBrowser Setup
WelcomeLabel2=This wizard installs KitBrowser {#MyAppVersion} for your Windows account â€” no administrator rights required.%n%nYour existing browsing data (bookmarks, history, downloads, and settings) is stored separately in:%n%LOCALAPPDATA%\kitbw\User Data%n%nand is preserved across upgrades and uninstalls.
FinishedHeadingLabel=KitBrowser is ready
FinishedLabelNoIcons=KitBrowser {#MyAppVersion} has been installed on your computer.
FinishedLabel=KitBrowser {#MyAppVersion} has been installed on your computer. You can launch it from the Start menu at any time.

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Files]
Source: "{#MyPayloadDir}\kitbw.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyPayloadDir}\WebView2Loader.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyPayloadDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyPayloadDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyPayloadDir}\ADDITIONAL-PERMISSIONS.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyPayloadDir}\WEBVIEW2-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyPayloadDir}\WEBVIEW2-NOTICE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyPayloadDir}\TRACKER-LIST-NOTICE.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\{#MyAppName}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; Comment: "Launch KitBrowser"
Name: "{userdesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; Tasks: desktopicon; Comment: "Launch KitBrowser"

[Registry]
; Per-user HTTP/HTTPS browser registration (Windows Default Apps)
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "KitBrowser"; ValueData: "Software\Clients\StartMenuInternet\KitBrowser\Capabilities"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\KitBrowser"; ValueType: string; ValueName: ""; ValueData: "KitBrowser"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\KitBrowser\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "KitBrowser"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\KitBrowser\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Lightweight native Win32 and WebView2 browser"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\KitBrowser\Capabilities\URLAssociations"; ValueType: string; ValueName: "http"; ValueData: "KitBrowser.URL"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\KitBrowser\Capabilities\URLAssociations"; ValueType: string; ValueName: "https"; ValueData: "KitBrowser.URL"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\KitBrowser\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"""
Root: HKCU; Subkey: "Software\Classes\KitBrowser.URL"; ValueType: string; ValueName: ""; ValueData: "KitBrowser URL"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\KitBrowser.URL"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\KitBrowser.URL\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#MyAppExeName},0"
Root: HKCU; Subkey: "Software\Classes\KitBrowser.URL\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" ""%1"""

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
      'KitBrowser requires the Microsoft Edge WebView2 Runtime (Evergreen) to display web pages.' + #13#10 + #13#10 +
      'It was not detected on this system. Open Microsoft''s official download page now?' + #13#10 +
      '(You can still continue installing KitBrowser and install the Runtime afterwards.)',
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
