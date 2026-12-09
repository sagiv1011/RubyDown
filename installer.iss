; Inno Setup Script for RubyDown
; Compiles into RubyDown-Setup.exe with complete Windows Add/Remove Programs integration

#define MyAppName "RubyDown"
#define MyAppVersion "1.0.1"
#define MyAppPublisher "RubyDown"
#define MyAppExeName "RubyDown.exe"

[Setup]
AppId={{D8F9A4E2-5B3C-4E1D-9F6A-2C8B7E5D4A31}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={localappdata}\Programs\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
OutputDir=Output
OutputBaseFilename=RubyDown-Setup
SetupIconFile=src\app_icon.ico
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest
UninstallDisplayIcon={app}\app_icon.ico
UninstallDisplayName={#MyAppName}
CloseApplications=force
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "hebrew"; MessagesFile: "compiler:Languages\Hebrew.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[CustomMessages]
english.InstallingWebView2=Installing Microsoft Edge WebView2 Runtime...
hebrew.InstallingWebView2=מתקין רכיב Microsoft Edge WebView2 Runtime...
russian.InstallingWebView2=Установка Microsoft Edge WebView2 Runtime...

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "tools\MicrosoftEdgeWebview2Setup.exe"; DestDir: "{tmp}"; Flags: deleteafterinstall ignoreversion
Source: "dist\RubyDown\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "dist\RubyDown\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "src\app_icon.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\app_icon.ico"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\app_icon.ico"; Tasks: desktopicon

[Run]
Filename: "{tmp}\MicrosoftEdgeWebview2Setup.exe"; Parameters: "/silent /install"; StatusMsg: "{cm:InstallingWebView2}"; Flags: waituntilterminated; Check: IsWebView2Needed
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[Code]
// Check if Microsoft Edge WebView2 Runtime is installed
function IsWebView2Needed(): Boolean;
var
  Version: String;
begin
  Result := True;
  if RegQueryStringValue(HKEY_LOCAL_MACHINE, 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version) then
  begin
    if (Version <> '') and (Version <> '0.0.0.0') then
      Result := False;
  end;
  if Result and RegQueryStringValue(HKEY_LOCAL_MACHINE, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version) then
  begin
    if (Version <> '') and (Version <> '0.0.0.0') then
      Result := False;
  end;
  if Result and RegQueryStringValue(HKEY_CURRENT_USER, 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version) then
  begin
    if (Version <> '') and (Version <> '0.0.0.0') then
      Result := False;
  end;
end;

// Helper function to terminate RubyDown process cleanly
function KillRubyDownProcess(): Boolean;
var
  ResultCode: Integer;
begin
  Exec('taskkill.exe', '/F /IM RubyDown.exe /T', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Result := True;
end;

// When the installer launches: immediately close any running RubyDown process
function InitializeSetup(): Boolean;
begin
  KillRubyDownProcess();
  Sleep(300);
  Result := True;
end;

// Right before installing files: ensure all locked files are freed
function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  KillRubyDownProcess();
  Sleep(300);
  Result := '';
end;

// When uninstalling: terminate process before deleting files
function InitializeUninstall(): Boolean;
begin
  KillRubyDownProcess();
  Sleep(300);
  Result := True;
end;
