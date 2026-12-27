; KitBW Windows x64 Per-User Installer (Inno Setup 6)
; Packages the verified release/kitbw-win-x64-rc2/ build directly without altering browser functionality.

#define MyAppName "KitBW"
#define MyAppVersion "0.1.0-rc2"
#define MyAppPublisher "KitBW"
#define MyAppExeName "kitbw.exe"
#define MyAppId "{{8F3B7D92-4C1E-4A6B-9E25-7C04A8D31F62}"
#define MyPayloadDir "..\release\kitbw-win-x64-rc2"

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
OutputBaseFilename=KitBW-Setup-x64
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
VersionInfoVersion=0.1.0.2
VersionInfoProductName={#MyAppName}
VersionInfoDescription={#MyAppName} Setup (Windows x64 RC2)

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
  // Apply KitBW Graphite charcoal + off-white + soft lavender styling to modern wizard surfaces
  WizardForm.Color := $00241C1A;              // #1A1C24 (BGR)
  WizardForm.MainPanel.Color := $00241C1A;    // #1A1C24
  WizardForm.InnerPage.Color := $00241C1A;    // #1A1C24
  WizardForm.WelcomePage.Color := $00181312;  // #121318
  WizardForm.FinishedPage.Color := $00181312; // #121318
  WizardForm.PageNameLabel.Font.Color := $00F6F0EE;      // #EEF0F6
  WizardForm.PageDescriptionLabel.Font.Color := $00BFADA5; // #A5ADBF
  WizardForm.WelcomeLabel1.Font.Color := $00F6F0EE;      // #EEF0F6
  WizardForm.WelcomeLabel2.Font.Color := $00BFADA5;      // #A5ADBF
  WizardForm.FinishedHeadingLabel.Font.Color := $00F6F0EE;
  WizardForm.FinishedLabel.Font.Color := $00BFADA5;
  WizardForm.SelectDirLabel.Font.Color := $00F6F0EE;
  WizardForm.SelectDirBrowseLabel.Font.Color := $00BFADA5;
  WizardForm.DiskSpaceLabel.Font.Color := $00BFADA5;
  WizardForm.SelectTasksLabel.Font.Color := $00F6F0EE;
  WizardForm.StatusLabel.Font.Color := $00F6F0EE;
  WizardForm.FilenameLabel.Font.Color := $00BFADA5;
  WizardForm.DirEdit.Color := $00181312;
  WizardForm.DirEdit.Font.Color := $00F6F0EE;
  WizardForm.TasksList.Color := $00181312;
  WizardForm.TasksList.Font.Color := $00F6F0EE;
  WizardForm.RunList.Color := $00181312;
  WizardForm.RunList.Font.Color := $00F6F0EE;
end;
