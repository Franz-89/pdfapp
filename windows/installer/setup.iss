; The installer: for one person, without an administrator, in their own folders.
;
; The names (AppName, AppExe, WindowClass...) and our texts are written before and after this file
; by `cargo xtask windows-package`, which builds it.

[Setup]
AppId={#AppName}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#Publisher}
AppPublisherURL={#AppUrl}
AppSupportURL={#AppUrl}/issues
AppUpdatesURL={#AppUrl}
VersionInfoVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\{#AppName}
PrivilegesRequired=lowest
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\{#AppExe}
SetupIconFile={#Icon}
ArchitecturesAllowed={#Arch}
ArchitecturesInstallIn64BitMode={#Arch}
MinVersion=10.0
ChangesAssociations=yes
; Tells the programs that are open that the PATH has changed.
ChangesEnvironment=yes
; The app is closed by the code below, which stops before touching anything when it cannot.
CloseApplications=no
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
OutputDir={#Output}
OutputBaseFilename={#OutputName}

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "addtopath"; Description: "{cm:AddToPath}"; GroupDescription: "{cm:CommandLineGroup}"

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

; The app is offered in "Open with" and is never made the program of a kind of file.
; A key above ours is removed only when nothing is left in it. Uninstalling goes from the bottom.
[Registry]
Root: HKCU; Subkey: "Software\Classes\Applications"; Flags: uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\Classes\Applications\{#AppExe}"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "{#AppName}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".pdf"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".jpg"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".jpeg"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".png"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\Applications\{#AppExe}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""
; So that Win+R finds it.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\{#AppExe}"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExe}"; Flags: uninsdeletekey

[Code]
const
  EnvironmentKey = 'Environment';
  { What we did to the PATH, to undo exactly that. }
  StateKey = 'Software\{#AppName}\Installer';
  CurrentUser = $80000001;
  { Any type of value, as written: the %VARIABLES% are not replaced. }
  AnyTypeAsWritten = $1000FFFF;
  TypeText = 1;
  WmClose = $0010;

function RegGetValueW(Key: DWORD; SubKey, ValueName: String; Flags: DWORD; var ValueType: DWORD;
  Data: DWORD; var Size: DWORD): Longint;
  external 'RegGetValueW@advapi32.dll stdcall';

{ ----- The PATH ----- }

function CommandFolder: String;
begin
  Result := ExpandConstant('{app}\bin');
end;

{ Where `Entry` is among the folders of `Path`, or zero. }
function FindEntry(const Path, Entry: String; var Length_: Integer): Integer;
var
  Start, Finish: Integer;
  Part: String;
begin
  Result := 0;
  Start := 1;
  while Start <= Length(Path) do
  begin
    Finish := Start;
    while (Finish <= Length(Path)) and (Path[Finish] <> ';') do
      Finish := Finish + 1;
    Part := Copy(Path, Start, Finish - Start);
    if CompareText(RemoveBackslash(Part), RemoveBackslash(Entry)) = 0 then
    begin
      Result := Start;
      Length_ := Finish - Start;
      exit;
    end;
    Start := Finish + 1;
  end;
end;

{ The PATH keeps its type: %VARIABLES% work only in one of the two. }
function WritePath(const Path: String): Boolean;
var
  Kind, Size: DWORD;
begin
  Size := 0;
  Kind := 0;
  if (RegGetValueW(CurrentUser, EnvironmentKey, 'Path', AnyTypeAsWritten, Kind, 0, Size) = 0)
    and (Kind = TypeText) then
    Result := RegWriteStringValue(HKCU, EnvironmentKey, 'Path', Path)
  else
    Result := RegWriteExpandStringValue(HKCU, EnvironmentKey, 'Path', Path);
end;

{ Takes away what was added, and leaves every other character as it was. }
procedure RemoveFromPath;
var
  Added, Path: String;
  Start, Count: Integer;
  Created: Cardinal;
begin
  if not RegQueryStringValue(HKCU, StateKey, 'PathAdded', Added) then
    exit;
  if RegQueryStringValue(HKCU, EnvironmentKey, 'Path', Path) then
  begin
    Start := FindEntry(Path, Added, Count);
    if Start > 0 then
    begin
      if Start + Count <= Length(Path) then
        Delete(Path, Start, Count + 1)
      else if Start > 1 then
        Delete(Path, Start - 1, Count + 1)
      else
        Delete(Path, Start, Count);
      if not RegQueryDWordValue(HKCU, StateKey, 'PathCreated', Created) then
        Created := 0;
      if (Path = '') and (Created = 1) then
        RegDeleteValue(HKCU, EnvironmentKey, 'Path')
      else
        WritePath(Path);
    end;
  end;
  RegDeleteValue(HKCU, StateKey, 'PathAdded');
  RegDeleteValue(HKCU, StateKey, 'PathCreated');
end;

procedure AddToPath;
var
  Path, Added: String;
  Count: Integer;
  Exists: Boolean;
begin
  { The folder may have changed since the last time. }
  if RegQueryStringValue(HKCU, StateKey, 'PathAdded', Added)
    and (CompareText(Added, CommandFolder) <> 0) then
    RemoveFromPath;
  Exists := RegValueExists(HKCU, EnvironmentKey, 'Path');
  Path := '';
  { A value that cannot be read as a text is not ours to replace. }
  if Exists and not RegQueryStringValue(HKCU, EnvironmentKey, 'Path', Path) then
    exit;
  { There already: from the last time, or put there by the person, who keeps it. }
  if FindEntry(Path, CommandFolder, Count) > 0 then
    exit;
  if Path = '' then
    Path := CommandFolder
  else if Path[Length(Path)] = ';' then
    Path := Path + CommandFolder + ';'
  else
    Path := Path + ';' + CommandFolder;
  if not WritePath(Path) then
    exit;
  RegWriteStringValue(HKCU, StateKey, 'PathAdded', CommandFolder);
  if not Exists then
    RegWriteDWordValue(HKCU, StateKey, 'PathCreated', 1);
end;

{ ----- Closing what is open ----- }

{ A program that runs, or a library that is loaded, cannot be opened for writing. }
function IsInUse(const Name: String): Boolean;
var
  Stream: TFileStream;
  Path: String;
begin
  Result := False;
  Path := ExpandConstant('{app}\') + Name;
  if not FileExists(Path) then
    exit;
  try
    Stream := TFileStream.Create(Path, fmOpenReadWrite or fmShareDenyNone);
    Stream.Free;
  except
    Result := True;
  end;
end;

function AnythingInUse: Boolean;
begin
  Result := IsInUse('{#AppExe}') or IsInUse('{#WorkerExe}') or IsInUse('pdfium.dll')
    or IsInUse('bin\{#CliExe}');
end;

{ Asks the windows of the app to close, as their close button does: with work running the app
  asks the person first. False when something of ours is still running. }
function CloseTheApp: Boolean;
var
  Window, Asked: HWND;
  Tries: Integer;
begin
  Result := not AnythingInUse;
  if Result then
    exit;
  if FindWindowByClassName('{#WindowClass}') <> 0 then
    if SuppressibleMsgBox(CustomMessage('AppOpen'), mbInformation, MB_OKCANCEL, IDOK) <> IDOK then
      exit;
  Asked := 0;
  for Tries := 1 to 150 do
  begin
    Window := FindWindowByClassName('{#WindowClass}');
    if (Window <> 0) and (Window <> Asked) then
    begin
      PostMessage(Window, WmClose, 0, 0);
      Asked := Window;
    end;
    Sleep(100);
    if not AnythingInUse then
    begin
      Result := True;
      exit;
    end;
  end;
end;

{ ----- Install ----- }

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not CloseTheApp then
    Result := CustomMessage('StillRunning');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    if WizardIsTaskSelected('addtopath') then
      AddToPath
    else
      RemoveFromPath;
  end;
end;

{ ----- Uninstall ----- }

function InitializeUninstall: Boolean;
begin
  Result := CloseTheApp;
  if not Result then
    SuppressibleMsgBox(CustomMessage('StillRunning'), mbError, MB_OK, IDOK);
end;

{ The settings are kept, unless the person says otherwise. Without questions, only when the
  uninstaller is started with /DELETESETTINGS. }
function DeletesSettings: Boolean;
var
  Index: Integer;
begin
  Result := False;
  for Index := 1 to ParamCount do
    if CompareText(ParamStr(Index), '/DELETESETTINGS') = 0 then
      Result := True;
  if not Result and not UninstallSilent then
    Result := MsgBox(CustomMessage('DeleteSettings'), mbConfirmation,
      MB_YESNO or MB_DEFBUTTON2) = IDYES;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Folder: String;
begin
  if CurUninstallStep = usUninstall then
  begin
    RemoveFromPath;
    RegDeleteKeyIfEmpty(HKCU, StateKey);
    RegDeleteKeyIfEmpty(HKCU, 'Software\{#AppName}');
  end;
  if CurUninstallStep = usPostUninstall then
  begin
    Folder := ExpandConstant('{userappdata}\{#AppName}');
    if DirExists(Folder) and DeletesSettings then
    begin
      DeleteFile(Folder + '\{#SettingsFile}');
      RemoveDir(Folder);
    end;
  end;
end;
