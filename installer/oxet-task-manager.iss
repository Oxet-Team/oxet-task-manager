#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef AppSourceDir
  #define AppSourceDir "..\target\release"
#endif

#define AppName "Oxet Task Manager"
#define AppPublisher "Oxet Team"
#define AppExeName "oxet-task-manager.exe"
#define AppURL "https://github.com/Oxet-Team/oxet-task-manager"

[Setup]
AppId={{ABD68B01-7B2E-427B-A053-01DD0BF4452F}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}/issues
AppUpdatesURL={#AppURL}/releases
VersionInfoVersion={#AppVersion}
VersionInfoProductVersion={#AppVersion}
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

[Files]
Source: "{#AppSourceDir}\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "Launch {#AppName}"; Flags: nowait postinstall skipifsilent runasoriginaluser

[UninstallRun]
Filename: "{app}\{#AppExeName}"; Parameters: "--remove-task-manager-replacement"; RunOnceId: "RemoveTaskManagerReplacement"; Flags: runhidden waituntilterminated skipifdoesntexist

[Code]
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
