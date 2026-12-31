; Compile through scripts\build-installer.ps1 using the ZIP's staged payload.
#if Ver < EncodeVer(7, 0, 0)
  #error Inno Setup 7 is required
#endif

#ifdef DebugSetup
  #define DesktopDir "{%BRATAN_TEST_DESKTOP|{userdesktop}}"
#else
  #define DesktopDir "{userdesktop}"
#endif

[Setup]
AppId=Bratan
AppName=Bratan
AppVersion={#AppVersion}
VersionInfoVersion={#AppVersion}.0
AppPublisher=Bratan
PrivilegesRequired=lowest
SetupArchitecture=x64
ArchitecturesAllowed=x64compatible
MinVersion=10.0.17763
DefaultDirName={localappdata}\Programs\Bratan
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\bratan.exe
SetupIconFile={#Payload}\bratan.ico
OutputDir=..\dist
OutputBaseFilename=Bratan-Setup-{#AppVersion}-x64
Compression=lzma2
CompressionThreads=1
SolidCompression=yes
ChangesEnvironment=yes
CloseApplications=no
WizardStyle=modern dynamic

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked
Name: "startmenuicon"; Description: "Create a Start Menu shortcut"
Name: "path"; Description: "Add Bratan, bratan-cli and br to my PATH"
Name: "terminal"; Description: "Register Bratan as a terminal option in Windows (choose the default separately)"; Flags: unchecked checkedonce; Check: CanRegister

[Files]
; Read these two before copying anything, even on a first install.
Source: "{#Payload}\setup.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Payload}\terminal.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Payload}\*"; Excludes: "setup.ps1,terminal.ps1"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
; Use the same path and toast identity as notify::default_shortcut.
Name: "{%APPDATA}\Microsoft\Windows\Start Menu\Programs\Bratan"; Filename: "{app}\bratan.exe"; WorkingDir: "{%USERPROFILE}"; AppUserModelID: "Bratan.Terminal"; Tasks: startmenuicon; Flags: uninsneveruninstall
Name: "{#DesktopDir}\Bratan"; Filename: "{app}\bratan.exe"; WorkingDir: "{%USERPROFILE}"; AppUserModelID: "Bratan.Terminal"; Tasks: desktopicon; Flags: uninsneveruninstall

[UninstallDelete]
Type: files; Name: "{app}\bratan.no-start-menu"
Type: files; Name: "{app}\bratan-cli.exe.old"
Type: files; Name: "{app}\br.exe.old"
Type: files; Name: "{app}\wr.exe.old"

[Code]
var
  PackageAvailable, IntegrationFailed: Boolean;

function RunIntegration(const Action, Arguments: String): String;
var
  Code: Integer;
  Output: TExecOutput;
  Dir, Params: String;
begin
  if IsUninstaller then Dir := ExpandConstant('{app}')
  else Dir := ExpandConstant('{tmp}');
  Params := '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' +
    Dir + '\setup.ps1" -Action ' + Action + Arguments +
    ' -DesktopLink "' + ExpandConstant('{#DesktopDir}\Bratan.lnk') + '"';
  Result := '';
  if not ExecAndCaptureOutput(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    Params, Dir, SW_HIDE, ewWaitUntilTerminated, Code, Output) then
    Result := SysErrorMessage(Code)
  else if Code <> 0 then begin
    Result := 'Bratan integration failed. Run Setup again to repair the installation.';
    if GetArrayLength(Output.StdErr) > 0 then Result := Output.StdErr[0];
  end;
  if Result <> '' then Log(Action + ': ' + Result);
end;

function PackageArgument: String;
begin
  Result := ' -Package "' + ExpandConstant('{src}\Bratan.Terminal.msix') + '"';
end;

procedure InitializeWizard;
begin
  ExtractTemporaryFile('setup.ps1');
  ExtractTemporaryFile('terminal.ps1');
  if FileExists(ExpandConstant('{src}\Bratan.Terminal.msix')) then
    PackageAvailable := RunIntegration('Offer', PackageArgument) = '';
end;

function CanRegister: Boolean;
begin
  Result := PackageAvailable;
end;

function InstallArguments: String;
begin
  Result := ' -Location "' + ExpandConstant('{app}') + '"';
  if WizardIsTaskSelected('desktopicon') then Result := Result + ' -DesktopIcon';
  if WizardIsTaskSelected('startmenuicon') then Result := Result + ' -StartMenuIcon';
  if WizardIsTaskSelected('path') then Result := Result + ' -AddPath';
  if PackageAvailable and WizardIsTaskSelected('terminal') then
    Result := Result + PackageArgument;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := RunIntegration('Check', InstallArguments);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Error: String;
begin
  if CurStep = ssPostInstall then begin
    Error := RunIntegration('Finish', InstallArguments);
    IntegrationFailed := Error <> '';
    if IntegrationFailed then
      SuppressibleMsgBox('Bratan was installed, but setup of Windows integration failed.' + #13#10 +
        Error, mbError, MB_OK, IDOK);
  end;
end;

function GetCustomSetupExitCode: Integer;
begin
  if IntegrationFailed then Result := 10 else Result := 0;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Error: String;
begin
  if CurUninstallStep = usUninstall then begin
    Error := RunIntegration('Remove', ' -Location "' + ExpandConstant('{app}') + '"');
    if Error <> '' then begin
      SuppressibleMsgBox(Error, mbError, MB_OK, IDOK);
      Abort;
    end;
  end;
end;
