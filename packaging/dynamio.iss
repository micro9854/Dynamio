; Dynamio installer (Inno Setup 6). Build with packaging\build.ps1, or:
;   iscc /DAppVersion=0.1.0 packaging\dynamio.iss
; Per-user install (no admin prompt) into %LOCALAPPDATA%\Programs\Dynamio, matching the
; per-user "Start with Windows" entry the app itself manages.

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#define AppName "Dynamio"
#define AppExe "dynamio.exe"

[Setup]
; Never change AppId: upgrades and the uninstaller find the installed copy by it.
AppId={{7E3C9A52-4D1B-4C8E-9F26-D9A1B8E4C731}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Dynamio
VersionInfoVersion={#AppVersion}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\target\installer
OutputBaseFilename=Dynamio-Setup-{#AppVersion}
SetupIconFile=dynamio.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
WizardStyle=modern
Compression=lzma2/ultra
SolidCompression=yes
; Dynamio is asked to quit cleanly below; don't let Restart Manager kill it.
CloseApplications=no

[Tasks]
Name: "autostart"; Description: "Start Dynamio when I sign in to Windows"; GroupDescription: "Startup:"
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Files]
Source: "..\target\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion isreadme
Source: "..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; The same value the app's own "Start with Windows" toggle writes.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#AppName}"; ValueData: """{app}\{#AppExe}"""; Tasks: autostart; Flags: uninsdeletevalue

[Run]
Filename: "{app}\{#AppExe}"; Description: "Launch Dynamio now"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\{#AppExe}"; Parameters: "--quit"; Flags: runhidden waituntilterminated; RunOnceId: "QuitDynamio"

[Code]
// Ask a running Dynamio to quit cleanly (it gives the Windows taskbar back). If it can't,
// stop it and put the taskbar back with the exe's --restore-taskbar.
procedure StopDynamio(Exe: String);
var
  Code: Integer;
begin
  if not FileExists(Exe) then Exit;
  if Exec(Exe, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0) then Exit;
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM {#AppExe}', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Sleep(500);
  Exec(Exe, '--restore-taskbar', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopDynamio(ExpandConstant('{app}\{#AppExe}'));
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Code: Integer;
begin
  if CurUninstallStep = usUninstall then
  begin
    // [UninstallRun] already asked it to quit; make sure, before the files go.
    StopDynamio(ExpandConstant('{app}\{#AppExe}'));
    // Remove the startup entry even if the user turned it on from Dynamio's own Settings.
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', '{#AppName}');
  end;
  if (CurUninstallStep = usPostUninstall) and not UninstallSilent then
  begin
    if DirExists(ExpandConstant('{userappdata}\Dynamio')) then
      if MsgBox('Also delete your Dynamio settings (' + ExpandConstant('{userappdata}\Dynamio') + ')?',
                mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(ExpandConstant('{userappdata}\Dynamio'), True, True, True);
  end;
end;
