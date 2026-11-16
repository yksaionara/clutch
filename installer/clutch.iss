; Clutch installer (Inno Setup 6).
; Built by scripts/build-release.ps1, which passes /DAppVersion=x.y.z and /DStageDir=...
;
; Per-user install into %LOCALAPPDATA%\Programs\Clutch: no admin prompt, and the in-app
; updater can install new versions silently.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef StageDir
  #define StageDir "..\dist\stage"
#endif
#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

[Setup]
AppId={{6F1C2A7E-4B8D-4C1E-9A3F-C1A7C4C1D2E3}
AppName=Clutch
AppVersion={#AppVersion}
AppVerName=Clutch {#AppVersion}
AppPublisher=Clutch contributors
AppPublisherURL=https://github.com/yksaionara/clutch
AppSupportURL=https://github.com/yksaionara/clutch/issues
AppUpdatesURL=https://github.com/yksaionara/clutch/releases
DefaultDirName={localappdata}\Programs\Clutch
DefaultGroupName=Clutch
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir={#OutputDir}
OutputBaseFilename=Clutch-Setup-{#AppVersion}
SetupIconFile=..\assets\logo.ico
UninstallDisplayIcon={app}\clutch.exe
UninstallDisplayName=Clutch
Compression=lzma2/ultra64
SolidCompression=yes
LZMAUseSeparateProcess=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041
CloseApplications=yes
RestartApplications=no
VersionInfoVersion={#AppVersion}
VersionInfoProductName=Clutch
VersionInfoDescription=Clutch Setup
LicenseFile=..\LICENSE

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"
Name: "autostart"; Description: "Start Clutch with Windows (runs quietly in the tray)"; GroupDescription: "Startup:"

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\Clutch"; Filename: "{app}\clutch.exe"; Comment: "Lightweight game clipping"
Name: "{group}\Uninstall Clutch"; Filename: "{uninstallexe}"
Name: "{userdesktop}\Clutch"; Filename: "{app}\clutch.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Clutch"; ValueData: """{app}\clutch.exe"" --background"; Tasks: autostart; Flags: uninsdeletevalue

[Run]
; Normal (interactive) install: offer to launch.
Filename: "{app}\clutch.exe"; Description: "Launch Clutch"; Flags: nowait postinstall skipifsilent
; Silent update from inside the app: restart the background recorder afterwards.
Filename: "{app}\clutch.exe"; Parameters: "--background"; Flags: nowait; Check: IsRestartApp

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\Clutch\cache"
Type: filesandordirs; Name: "{localappdata}\Clutch\buffer"
Type: filesandordirs; Name: "{localappdata}\Clutch\logs"

[Code]
function IsRestartApp: Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), '/RESTARTAPP') = 0 then
      Result := True;
end;

function WebView2Installed: Boolean;
var
  V: String;
begin
  Result :=
    RegQueryStringValue(HKLM, 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', V) or
    RegQueryStringValue(HKCU, 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', V) or
    RegQueryStringValue(HKLM, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', V);
  if Result and ((V = '') or (V = '0.0.0.0')) then
    Result := False;
end;

{ Ask a running Clutch to finish recordings and exit before files are replaced. }
procedure StopRunningClutch;
var
  Code: Integer;
  Exe: String;
begin
  Exe := ExpandConstant('{app}\clutch.exe');
  if FileExists(Exe) then
    Exec(Exe, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Sleep(1500);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM clutch-ui.exe /F', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM clutch.exe /F', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopRunningClutch;
  Result := '';
end;

function InitializeSetup: Boolean;
var
  ErrorCode: Integer;
begin
  Result := True;
  if not WebView2Installed then
  begin
    if not WizardSilent then
      if MsgBox('Clutch''s window uses the Microsoft Edge WebView2 Runtime, which is missing on this PC.' + #13#10 +
                'Recording works without it, but you need it to open the library and editor.' + #13#10#13#10 +
                'Open the download page now?', mbConfirmation, MB_YESNO) = IDYES then
        ShellExec('open', 'https://developer.microsoft.com/microsoft-edge/webview2/', '', '', SW_SHOWNORMAL, ewNoWait, ErrorCode);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  { The app itself registers "start with Windows" (Settings), so remove it regardless of
    whether the installer's autostart task created it. }
  if CurUninstallStep = usUninstall then
  begin
    { Make sure the recorder and window have fully exited so no file stays locked. }
    StopRunningClutch;
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Clutch');
  end;
  if CurUninstallStep = usPostUninstall then
  begin
    if not UninstallSilent then
      if MsgBox('Also delete your Clutch settings and clip library database?' + #13#10 +
                '(Your video files in Videos\Clutch are always kept.)', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(ExpandConstant('{userappdata}\Clutch'), True, True, True);
  end;
end;
