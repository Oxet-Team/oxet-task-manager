#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef AppNumericVersion
  #define AppNumericVersion AppVersion
#endif
#ifndef AppSourceDir
  #define AppSourceDir "..\target\release"
#endif

#define AppName "Oxet Task Manager"
#define AppPublisher "Oxet Team"
#define AppExeName "oxet-task-manager.exe"
#define HelperExeName "oxet-network-helper.exe"
#define HelperService "OxetNetworkHelper"
#define PriorityExeName "oxet-priority-helper.exe"
#define PriorityService "OxetPriorityHelper"
#define AppURL "https://github.com/Oxet-Team/oxet-task-manager"

[Setup]
AppId={{ABD68B01-7B2E-427B-A053-01DD0BF4452F}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}/issues
AppUpdatesURL={#AppURL}/releases
VersionInfoVersion={#AppNumericVersion}
VersionInfoProductVersion={#AppNumericVersion}
VersionInfoTextVersion={#AppVersion}
VersionInfoProductTextVersion={#AppVersion}
VersionInfoCompany={#AppPublisher}
VersionInfoDescription={#AppName} installer
VersionInfoProductName={#AppName}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
AllowNoIcons=yes
OutputDir=..\dist
OutputBaseFilename=OxetTaskManager-Setup-{#AppVersion}-x64
SetupIconFile=..\crates\tm-ui\app.ico
UninstallDisplayIcon={app}\{#AppExeName}
UninstallDisplayName={#AppName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=admin
; The personal shortcuts Oxet makes are removed for the user who uninstalls.
UsedUserAreasWarning=no
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=no
RestartApplications=no
UsePreviousAppDir=yes
SetupLogging=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "networkhelper"; Description: "Set up the helper for network use per app, so Oxet never has to ask for an administrator. It only runs while you use it."; GroupDescription: "Network:"

[Files]
Source: "{#AppSourceDir}\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#AppSourceDir}\{#HelperExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#AppSourceDir}\{#PriorityExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"

[InstallDelete]
; Earlier versions made a shared desktop icon, which cannot follow the accent
; color of each user.
Type: files; Name: "{autodesktop}\{#AppName}.lnk"; Tasks: desktopicon

[UninstallDelete]
Type: files; Name: "{userprograms}\{#AppName}.lnk"
Type: files; Name: "{userdesktop}\{#AppName}.lnk"
Type: files; Name: "{localappdata}\Oxet\Task Manager\logo-*.ico"

[Run]
Filename: "{app}\{#HelperExeName}"; Parameters: "--install"; StatusMsg: "Setting up the network helper..."; Flags: runhidden waituntilterminated; Check: WantsNetworkHelper
Filename: "{app}\{#HelperExeName}"; Parameters: "--uninstall"; Flags: runhidden waituntilterminated; Check: not WantsNetworkHelper
; Does nothing unless someone turned it on in Oxet.
Filename: "{app}\{#PriorityExeName}"; Parameters: "--after-update"; Flags: runhidden waituntilterminated
Filename: "{app}\{#AppExeName}"; Parameters: "--desktop-shortcut"; Flags: runasoriginaluser; Tasks: desktopicon; Check: not IsOxetUpdate
Filename: "{app}\{#AppExeName}"; Description: "Launch {#AppName}"; Flags: nowait postinstall skipifsilent runasoriginaluser
; Oxet was open when it started this update.
Filename: "{app}\{#AppExeName}"; Flags: nowait runasoriginaluser; Check: IsOxetUpdate

[UninstallRun]
Filename: "{app}\{#HelperExeName}"; Parameters: "--uninstall"; RunOnceId: "RemoveNetworkHelper"; Flags: runhidden waituntilterminated skipifdoesntexist
Filename: "{app}\{#PriorityExeName}"; Parameters: "--uninstall"; RunOnceId: "RemovePriorityHelper"; Flags: runhidden waituntilterminated skipifdoesntexist
Filename: "{app}\{#AppExeName}"; Parameters: "--remove-task-manager-replacement"; RunOnceId: "RemoveTaskManagerReplacement"; Flags: runhidden waituntilterminated skipifdoesntexist

[Code]
var
  HelperWasSetUp: Boolean;

function InitializeSetup: Boolean;
begin
  HelperWasSetUp := RegKeyExists(HKLM, 'SYSTEM\CurrentControlSet\Services\{#HelperService}');
  Result := True;
end;

{ Oxet started this Setup itself. Nobody sees the choices then, so everything
  stays as it is. }
function IsOxetUpdate: Boolean;
begin
  Result := ExpandConstant('{param:OXETUPDATE|0}') = '1';
end;

function WantsNetworkHelper: Boolean;
begin
  if IsOxetUpdate then
    Result := HelperWasSetUp
  else
    Result := WizardIsTaskSelected('networkhelper');
end;

{ A helper cleans up when it is stopped properly. Only one that does not react
  is ended. }
procedure StopHelper(Service, Exe: String);
var
  ResultCode: Integer;
begin
  if Exec(ExpandConstant('{sys}\sc.exe'), 'stop ' + Service, '', SW_HIDE,
    ewWaitUntilTerminated, ResultCode) and (ResultCode = 0) then
    Sleep(1500);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM ' + Exe + ' /F', '', SW_HIDE,
    ewWaitUntilTerminated, ResultCode);
end;

procedure StopRunningOxet;
var
  I: Integer;
  ResultCode: Integer;
begin
  if FindWindowByWindowName('{#AppName}') <> 0 then
  begin
    PostMessage(FindWindowByWindowName('{#AppName}'), $0010, 0, 0);
    for I := 1 to 50 do
    begin
      if FindWindowByWindowName('{#AppName}') = 0 then
        Break;
      Sleep(200);
    end;
  end;
  { Make sure any lingering helper or unresponsive window releases the exe. }
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM {#AppExeName} /F', '', SW_HIDE,
    ewWaitUntilTerminated, ResultCode);
  StopHelper('{#HelperService}', '{#HelperExeName}');
  StopHelper('{#PriorityService}', '{#PriorityExeName}');
end;

var
  HelperTaskChecked: Boolean;

{ Setup remembers the choice from last time, but the helper may have been set
  up in the app since then. An update must not remove it unasked. }
procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID = wpSelectTasks) and not HelperTaskChecked then
  begin
    HelperTaskChecked := True;
    if HelperWasSetUp and
      (ExpandConstant('{param:TASKS|}') = '') then
      WizardSelectTasks('networkhelper');
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopRunningOxet;
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    StopRunningOxet;
end;
