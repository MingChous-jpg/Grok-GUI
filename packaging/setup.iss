; Inno Setup 6 — elevated desktop install with an optional per-user CLI.
; Always creates Start Menu + Desktop shortcuts + Add/Remove Programs entry.
; CI and build-setup.ps1 pass the version from the release or Cargo.toml.

#ifndef MyAppVersion
  #define MyAppVersion "0.3.1"
#endif

#define MyAppName "Grok GUI"
#define MyAppPublisher "MingChous-jpg"
#define MyAppURL "https://github.com/MingChous-jpg/Grok-GUI"
#define MyAppExeName "GrokDesktop.exe"

[Setup]
AppId={{A8C3E2F1-9B4D-4E7A-8C2F-1D0E6B5A4932}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={autopf}\Grok Desktop
DefaultGroupName={#MyAppName}
; Show install folder so users see it is a real install (not portable).
DisableDirPage=no
DisableProgramGroupPage=yes
PrivilegesRequired=admin
OutputDir=..\dist
OutputBaseFilename=GrokDesktop-Setup-{#MyAppVersion}-windows-x64
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
AppCopyright=Copyright (C) 2026 Grok GUI contributors
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
VersionInfoVersion={#MyAppVersion}
VersionInfoCompany={#MyAppPublisher}
VersionInfoDescription={#MyAppName} Setup
VersionInfoProductName={#MyAppName}
; The app normally turns WM_CLOSE into "hide to tray". Force is the final
; Restart Manager fallback if the explicit process-tree shutdown below fails.
CloseApplications=force
RestartApplications=no
LicenseFile=..\LICENSE
; Allow reinstall / upgrade over the same AppId
UsePreviousAppDir=yes
UsePreviousGroup=yes
UsePreviousTasks=no
CreateUninstallRegKey=yes
ChangesEnvironment=yes
; Always show finished page with Launch checkbox
DisableFinishedPage=no

[Languages]
; English only in the wizard (app itself is EN/ZH). Avoids missing ISL on CI.
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "grokcli"; Description: "Install Grok CLI (downloads from xAI if not already installed)"; GroupDescription: "Optional components:"; Flags: unchecked

[Files]
; Stage folder filled by CI / build-setup.ps1 before iscc
Source: "stage\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "stage\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "stage\README.txt"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "stage\VERSION.txt"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "Install-GrokCli.ps1"; DestDir: "{app}"; Tasks: grokcli; Flags: ignoreversion

[Icons]
; Start Menu
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; Comment: "{#MyAppName}"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
; Desktop — always (real install, not portable)
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; Comment: "{#MyAppName}"

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent runasoriginaluser

[Code]
var
  CliDirPage: TInputDirWizardPage;
  DefaultCliDir, CliDirOverride: String;

procedure InitializeWizard;
begin
  DefaultCliDir := AddBackslash(GetEnv('USERPROFILE')) + '.grok\bin';
  CliDirOverride := ExpandConstant('{param:CLIDIR|}');
  CliDirPage := CreateInputDirPage(wpSelectTasks, 'Grok CLI installation folder',
    'Choose where to install Grok CLI for your Windows account.',
    'Choose a writable folder or use the default. Setup reuses an existing Grok CLI.', False, '');
  CliDirPage.Add('');
  CliDirPage.Values[0] := DefaultCliDir;
  if CliDirOverride <> '' then
    CliDirPage.Values[0] := CliDirOverride;
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = CliDirPage.ID) and not WizardIsTaskSelected('grokcli');
end;

procedure StopRunningGrokDesktop;
var
  ResultCode: Integer;
  AppExe, Command: String;
begin
  AppExe := ExpandConstant('{app}\{#MyAppExeName}');
  if FileExists(AppExe) then
  begin
    { Close-to-tray keeps the executable locked. Stop only this copy and its agent. }
    StringChangeEx(AppExe, '''', '''''', True);
    Command := 'Get-Process -Name GrokDesktop -ErrorAction SilentlyContinue | ' +
      'Where-Object { $_.Path -eq ''' + AppExe + ''' } | ' +
      'ForEach-Object { & (Join-Path $env:SystemRoot ''System32\taskkill.exe'') /F /T /PID $_.Id }';
    Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
      '-NoProfile -NonInteractive -Command "' + Command + '"', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    StopRunningGrokDesktop;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  { Runs before Inno Setup checks locked [Files] resources. }
  StopRunningGrokDesktop;
  Result := '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  ResultCode: Integer;
  StatusText, MessageText, Parameters, CliDir: String;
begin
  if (CurStep <> ssPostInstall) or not WizardIsTaskSelected('grokcli') then
    Exit;

  StatusText := WizardForm.StatusLabel.Caption;
  WizardForm.StatusLabel.Caption := 'Checking or downloading Grok CLI...';
  Parameters := '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' +
    ExpandConstant('{app}\Install-GrokCli.ps1') + '"';
  CliDir := Trim(CliDirPage.Values[0]);
  if (CliDirOverride <> '') or (CompareText(CliDir, DefaultCliDir) <> 0) then
    Parameters := Parameters + ' -InstallDir "' + AddBackslash(CliDir) + '."';
  try
    if not ExecAsOriginalUser(
      ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
      Parameters, '', SW_HIDE, ewWaitUntilTerminated, ResultCode) then
      ResultCode := -1;
  finally
    WizardForm.StatusLabel.Caption := StatusText;
  end;

  if ResultCode = 0 then
  begin
    Log('Grok CLI is available for the original user.');
    Exit;
  end;
  if ResultCode = 2 then
    MessageText := 'Grok CLI needs a local installation folder writable by your Windows account.'
  else
    MessageText := 'Grok CLI could not be downloaded or verified. Retry Setup or use the Grok Build installation guide.';
  Log(MessageText + ' (exit code ' + IntToStr(ResultCode) + ')');
  SuppressibleMsgBox(MessageText + #13#10 +
    'Grok GUI is installed. https://docs.grok.com/build', mbInformation, MB_OK, IDOK);
end;
