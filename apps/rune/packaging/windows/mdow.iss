; The Windows installer, built by installer.ps1 with Inno Setup 6.
;
; It installs for the current user, so Windows doesn't ask for an administrator.

#ifndef AppVersion
  #error Pass /DAppVersion=X.Y.Z
#endif
#ifndef Exe
  #error Pass /DExe=path\to\mdow.exe
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif

[Setup]
; Never change AppId: it is how a new version finds the one it replaces.
AppId={{45F5CEED-69F6-44C1-AF63-F698DC8AA145}
AppName=Mdow
AppVersion={#AppVersion}
AppVerName=Mdow {#AppVersion}
AppPublisher=Zain Wania
AppPublisherURL=https://mdow.wania.app
AppSupportURL=https://github.com/ZainW/mdow/issues
AppUpdatesURL=https://mdow.wania.app/download
VersionInfoVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\Mdow
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
; Rune needs Windows 10, version 1809.
MinVersion=10.0.17763
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesAssociations=yes
CloseApplications=yes
RestartApplications=no
SetupIconFile=mdow.ico
UninstallDisplayIcon={app}\mdow.exe
UninstallDisplayName=Mdow
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir={#OutputDir}
OutputBaseFilename=Mdow-{#AppVersion}-Windows-x64-Setup

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Exe}"; DestDir: "{app}"; DestName: "mdow.exe"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Mdow"; Filename: "{app}\mdow.exe"
Name: "{autodesktop}\Mdow"; Filename: "{app}\mdow.exe"; Tasks: desktopicon

[Registry]
; Mdow in "Open with" and Default apps. Windows lets only the user choose the default.
Root: HKA; Subkey: "Software\Classes\Mdow.Document"; ValueType: string; ValueData: "Markdown Document"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Mdow.Document\DefaultIcon"; ValueType: string; ValueData: "{app}\mdow.exe,0"
Root: HKA; Subkey: "Software\Classes\Mdow.Document\shell\open\command"; ValueType: string; ValueData: """{app}\mdow.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\Mdow.Page"; ValueType: string; ValueData: "HTML Document"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Mdow.Page\DefaultIcon"; ValueType: string; ValueData: "{app}\mdow.exe,0"
Root: HKA; Subkey: "Software\Classes\Mdow.Page\shell\open\command"; ValueType: string; ValueData: """{app}\mdow.exe"" ""%1"""
#sub OpenWith
  #define Ext Copy(Entry, 1, Pos("=", Entry) - 1)
  #define Kind Copy(Entry, Pos("=", Entry) + 1)
Root: HKA; Subkey: "Software\Classes\{#Ext}\OpenWithProgids"; ValueType: string; ValueName: "{#Kind}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Mdow\Capabilities\FileAssociations"; ValueType: string; ValueName: "{#Ext}"; ValueData: "{#Kind}"
#endsub
#dim Entries[5] {".md=Mdow.Document", ".markdown=Mdow.Document", ".mdx=Mdow.Document", ".html=Mdow.Page", ".htm=Mdow.Page"}
#define I 0
#define Entry ""
#for {I = 0; I < 5; I++} Entry = Entries[I], OpenWith
Root: HKA; Subkey: "Software\Mdow"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Mdow\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Mdow"
Root: HKA; Subkey: "Software\Mdow\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "A quiet place to read markdown"
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Mdow"; ValueData: "Software\Mdow\Capabilities"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\mdow.exe"; Description: "{cm:LaunchProgram,Mdow}"; Flags: nowait postinstall skipifsilent

[Code]
{ The Electron app (1.16.3 and before) has the same Start menu shortcut, so it goes first: removing
  it later would take ours. Its uninstaller keeps the user's settings. If it fails it is left as it
  was, to be tried again. }
function RemoveElectronApp: Boolean;
var
  Uninstaller, Dir: String;
  Code: Integer;
begin
  Result := True;
  if not RegQueryStringValue(HKCU,
    'Software\Microsoft\Windows\CurrentVersion\Uninstall\587c24db-0e64-52f4-8dff-df28e5659a39',
    'UninstallString', Uninstaller) then
    Exit;
  { "C:\...\Uninstall Mdow.exe" /currentuser }
  Delete(Uninstaller, 1, 1);
  Uninstaller := Copy(Uninstaller, 1, Pos('"', Uninstaller) - 1);
  if not FileExists(Uninstaller) then
    Exit;
  Dir := ExtractFileDir(Uninstaller);
  Log('Removing the Electron app in ' + Dir);
  { With _?= it runs in place, so this waits for it; it then can't delete itself. }
  Result := Exec(Uninstaller, '/currentuser /S _?=' + Dir, '', SW_HIDE, ewWaitUntilTerminated, Code)
    and (Code = 0);
  if Result then
  begin
    DeleteFile(Uninstaller);
    RemoveDir(Dir);
  end
  else
    Log('Its uninstaller ended with ' + IntToStr(Code));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if not RemoveElectronApp then
    Result := 'Setup couldn''t remove the earlier version of Mdow. Close it, then run Setup again.';
end;
