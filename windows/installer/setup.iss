; The installer: for one person, without an administrator, in their own folders.
;
; The names (AppName, AppExe, WindowClass...) and our texts are written before and after this file
; by `cargo xtask windows-package`, which builds it.

[Setup]
AppId={{{#Guid}}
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
; The processor is checked by the code below, which can say which installer to take.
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

; What an earlier version or a setup that was stopped half way may have left. A version that no
; longer has a file of an earlier one adds it here.
[InstallDelete]
Type: filesandordirs; Name: "{app}\licenses"; Check: IsInstalledHere
Type: files; Name: "{app}\is-*.tmp"
Type: files; Name: "{app}\bin\is-*.tmp"
Type: files; Name: "{app}\unins*.*"; Check: IsLeftByAStoppedSetup

; Setup removes only the folders it has made: after a setup stopped half way they are there already.
[UninstallDelete]
Type: dirifempty; Name: "{app}\bin"
Type: dirifempty; Name: "{app}"

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent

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
  { Our keys in the registry, by the identifier that never changes. }
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{{#Guid}}_is1';
  OurKey = 'Software\{{#Guid}}';
  { What we did to the PATH, to undo exactly that. }
  StateKey = 'Software\{{#Guid}}\Installer';
  CurrentUser = $80000001;
  { Any type of value, as written: the %VARIABLES% are not replaced. }
  AnyTypeAsWritten = $1000FFFF;
  TypeText = 1;
  WmClose = $0010;

type
  TWindowMessage = record
    Window: HWND;
    Message: Cardinal;
    WParam, LParam: Longint;
    Time: Cardinal;
    X, Y: Longint;
  end;

var
  { The person pressed Cancel while we wait for the app. }
  GivenUp: Boolean;
  Waiting: Boolean;

function RegGetValueW(Key: DWORD; SubKey, ValueName: String; Flags: DWORD; var ValueType: DWORD;
  Data: DWORD; var Size: DWORD): Longint;
  external 'RegGetValueW@advapi32.dll stdcall';
function PeekMessage(var Msg: TWindowMessage; Window: HWND; First, Last, Remove: Cardinal): BOOL;
  external 'PeekMessageW@user32.dll stdcall';
function TranslateMessage(var Msg: TWindowMessage): BOOL;
  external 'TranslateMessage@user32.dll stdcall';
function DispatchMessage(var Msg: TWindowMessage): Longint;
  external 'DispatchMessageW@user32.dll stdcall';
function FindWindowEx(Parent, After: HWND; ClassName: String; WindowName: Cardinal): HWND;
  external 'FindWindowExW@user32.dll stdcall';
function GetWindowThreadProcessId(Window: HWND; var Process: Cardinal): Cardinal;
  external 'GetWindowThreadProcessId@user32.dll stdcall';
function IsHungAppWindow(Window: HWND): BOOL;
  external 'IsHungAppWindow@user32.dll stdcall';
function IsIconic(Window: HWND): BOOL;
  external 'IsIconic@user32.dll stdcall';
function ShowWindow(Window: HWND; Command: Integer): BOOL;
  external 'ShowWindow@user32.dll stdcall';
function SetForegroundWindow(Window: HWND): BOOL;
  external 'SetForegroundWindow@user32.dll stdcall';
function OpenProcess(Access: Cardinal; Inherit: BOOL; Process: Cardinal): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function QueryFullProcessImageName(Process: THandle; Flags: Cardinal; Name: String;
  var Size: Cardinal): BOOL;
  external 'QueryFullProcessImageNameW@kernel32.dll stdcall';
function CreateFile(Name: String; Access, Share, Security, Disposition, Flags: Cardinal;
  Template: THandle): THandle;
  external 'CreateFileW@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): BOOL;
  external 'CloseHandle@kernel32.dll stdcall';
function GetFileAttributes(Name: String): Cardinal;
  external 'GetFileAttributesW@kernel32.dll stdcall';
function SetFileAttributes(Name: String; Attributes: Cardinal): BOOL;
  external 'SetFileAttributesW@kernel32.dll stdcall';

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

{ Lets the windows of this program be drawn and clicked while it waits. }
procedure Breathe;
var
  Msg: TWindowMessage;
begin
  while PeekMessage(Msg, 0, 0, 0, 1) do
  begin
    TranslateMessage(Msg);
    DispatchMessage(Msg);
  end;
  Sleep(100);
end;

{ The window of the app installed here. A copy run from another folder, such as that of the zip,
  is not ours to close. }
function OurWindow: HWND;
var
  Window: HWND;
  Id, Size: Cardinal;
  Process: THandle;
  Name: String;
begin
  Result := 0;
  Window := 0;
  repeat
    Window := FindWindowEx(0, Window, '{#WindowClass}', 0);
    if Window <> 0 then
    begin
      GetWindowThreadProcessId(Window, Id);
      { PROCESS_QUERY_LIMITED_INFORMATION }
      Process := OpenProcess($1000, False, Id);
      if Process <> 0 then
      begin
        Size := 1024;
        SetLength(Name, Size);
        if QueryFullProcessImageName(Process, 0, Name, Size) then
          if CompareText(Copy(Name, 1, Size), ExpandConstant('{app}\{#AppExe}')) = 0 then
            Result := Window;
        CloseHandle(Process);
      end;
    end;
  until (Window = 0) or (Result <> 0);
end;

{ Why the file cannot be replaced: zero when it can, or is not there. A program that runs and a
  library that is loaded cannot be opened for writing. }
function WriteError(const Path: String): Integer;
var
  Attributes: Cardinal;
  Handle: THandle;
begin
  Result := 0;
  if not FileExists(Path) then
    exit;
  { A file marked read-only is ours all the same: the mark would stop the new one. }
  Attributes := GetFileAttributes(Path);
  if (Attributes <> $FFFFFFFF) and (Attributes and 1 <> 0) then
    SetFileAttributes(Path, Attributes and not 1);
  { For writing, shared with everybody, and only if it exists. }
  Handle := CreateFile(Path, $40000000, 7, 0, 3, $80, 0);
  if Handle = $FFFFFFFF then
    Result := DLLGetLastError
  else
    CloseHandle(Handle);
end;

{ The first of our files in this folder that cannot be replaced. }
function FirstHeld(const Folder: String; var Error: Integer): String;
var
  Found: TFindRec;
begin
  Result := '';
  if FindFirst(Folder + '\*', Found) then
  try
    repeat
      if (Found.Name <> '.') and (Found.Name <> '..') then
      begin
        if Found.Attributes and FILE_ATTRIBUTE_DIRECTORY <> 0 then
          Result := FirstHeld(Folder + '\' + Found.Name, Error)
        else
        begin
          Error := WriteError(Folder + '\' + Found.Name);
          if Error <> 0 then
            Result := Folder + '\' + Found.Name;
        end;
      end;
    until (Result <> '') or not FindNext(Found);
  finally
    FindClose(Found);
  end;
end;

{ Empty when everything of ours can be replaced or removed, otherwise what to say. Only our own
  files are looked at: the folder may have others. }
function WhatIsHeld: String;
var
  Names: TStringList;
  Index, Error: Integer;
  Path: String;
begin
  Result := '';
  Names := TStringList.Create;
  try
    Names.Add('{#AppExe}');
    Names.Add('{#WorkerExe}');
    Names.Add('pdfium.dll');
    Names.Add('bin\{#CliExe}');
    Names.Add('LICENSE.txt');
    Names.Add('README.txt');
    for Index := 0 to Names.Count - 1 do
    begin
      Error := WriteError(ExpandConstant('{app}\') + Names[Index]);
      if Error <> 0 then
      begin
        Path := ExpandConstant('{app}\') + Names[Index];
        break;
      end;
    end;
  finally
    Names.Free;
  end;
  if Path = '' then
    Path := FirstHeld(ExpandConstant('{app}\licenses'), Error);
  if Path = '' then
    exit;
  { ERROR_ACCESS_DENIED: not another program, but the permissions of the file. }
  if Error = 5 then
    Result := FmtMessage(CustomMessage('CannotWrite'), [Path])
  { A sharing error on a program or a library means that it runs. }
  else if (CompareText(ExtractFileExt(Path), '.exe') = 0)
    or (CompareText(ExtractFileExt(Path), '.dll') = 0) then
    Result := CustomMessage('StillRunning')
  else
    Result := FmtMessage(CustomMessage('CannotReplace'), [Path]);
end;

{ Asks the window of the app to close, as its close button does: with work running the app asks
  the person first, so its window comes to the front and we wait as long as it answers, or until
  the person cancels. Without questions, we wait fifteen seconds. Empty when nothing of ours is
  held any more, otherwise what to say. }
function CloseTheApp(Status: TNewStaticText; IsSilent: Boolean): String;
var
  Window, Asked: HWND;
  Tries, Height: Integer;
begin
  Result := '';
  Height := 0;
  GivenUp := False;
  if OurWindow <> 0 then
  begin
    if SuppressibleMsgBox(CustomMessage('AppOpen'), mbInformation, MB_OKCANCEL, IDOK) <> IDOK then
    begin
      Result := CustomMessage('StillRunning');
      exit;
    end;
    if Status <> nil then
    begin
      { Room for the whole text, on more lines. }
      Height := Status.Height;
      Status.AutoSize := False;
      Status.WordWrap := True;
      Status.Height := ScaleY(56);
      Status.Caption := CustomMessage('Waiting');
      Status.Visible := True;
    end;
    Waiting := True;
    Asked := 0;
    Tries := 0;
    repeat
      Window := OurWindow;
      if Window = 0 then
        break;
      if IsHungAppWindow(Window) then
        Result := CustomMessage('NotResponding')
      else if Window <> Asked then
      begin
        if IsIconic(Window) then
          ShowWindow(Window, 9);
        SetForegroundWindow(Window);
        PostMessage(Window, WmClose, 0, 0);
        Asked := Window;
      end;
      Breathe;
      Tries := Tries + 1;
      if GivenUp or (IsSilent and (Tries > 150)) then
        Result := CustomMessage('StillRunning');
    until Result <> '';
    Waiting := False;
    if Status <> nil then
    begin
      Status.Caption := '';
      Status.Height := Height;
    end;
    if Result <> '' then
      exit;
  end;
  { The window goes before the program, and the program before its worker. }
  for Tries := 1 to 50 do
  begin
    Result := WhatIsHeld;
    if Result = '' then
      exit;
    Breathe;
  end;
end;

{ ----- Install ----- }

procedure GiveUpClick(Sender: TObject);
begin
  GivenUp := True;
end;


{ Whether the version installed for this person is in the folder chosen. }
function IsInstalledHere: Boolean;
var
  Folder: String;
begin
  Result := RegQueryStringValue(HKCU, UninstallKey, 'Inno Setup: App Path', Folder)
    and (CompareText(RemoveBackslash(Folder), RemoveBackslash(ExpandConstant('{app}'))) = 0);
end;

{ A setup stopped half way leaves its uninstaller, which nothing knows. Only in our own folder. }
function IsLeftByAStoppedSetup: Boolean;
begin
  Result := not RegKeyExists(HKCU, UninstallKey)
    and (CompareText(ExpandConstant('{app}'),
      ExpandConstant('{localappdata}\Programs\{#AppName}')) = 0);
end;

function InitializeSetup: Boolean;
var
  Installed: String;
  Theirs, Ours: Int64;
begin
  Result := {#IsRightProcessor};
  if not Result then
  begin
    SuppressibleMsgBox(CustomMessage('WrongProcessor'), mbCriticalError, MB_OK, IDOK);
    exit;
  end;
  if RegQueryStringValue(HKCU, UninstallKey, 'DisplayVersion', Installed)
    and StrToVersion(Installed, Theirs) and StrToVersion('{#AppVersion}', Ours)
    and (ComparePackedVersion(Theirs, Ours) > 0) then
    Result := SuppressibleMsgBox(FmtMessage(CustomMessage('Older'), [Installed]),
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Folder: String;
  Usual: TNotifyEvent;
  UsualResult: Integer;
begin
  { Installed elsewhere, the old copy would stay with nothing to remove it. }
  if RegQueryStringValue(HKCU, UninstallKey, 'Inno Setup: App Path', Folder)
    and not IsInstalledHere and FileExists(AddBackslash(Folder) + '{#AppExe}') then
  begin
    Result := FmtMessage(CustomMessage('OtherFolder'), [Folder]);
    exit;
  end;
  { The button only gives up waiting: its usual work would leave the wizard from under our feet. }
  Usual := WizardForm.CancelButton.OnClick;
  UsualResult := WizardForm.CancelButton.ModalResult;
  WizardForm.CancelButton.OnClick := @GiveUpClick;
  WizardForm.CancelButton.ModalResult := mrNone;
  WizardForm.CancelButton.Visible := True;
  WizardForm.CancelButton.Enabled := True;
  Result := CloseTheApp(WizardForm.PreparingLabel, WizardSilent);
  WizardForm.CancelButton.OnClick := Usual;
  WizardForm.CancelButton.ModalResult := UsualResult;
end;

{ The same for the cross of the window. }
procedure CancelButtonClick(CurPageID: Integer; var Cancel, Confirm: Boolean);
begin
  if Waiting then
  begin
    GivenUp := True;
    Cancel := False;
  end;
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

{ After the person has said yes, and before anything is removed: stopping here removes nothing. }
procedure CloseBeforeRemoving;
var
  Status: TNewStaticText;
  Problem: String;
  Window: HWND;
begin
  Status := nil;
  if not UninstallSilent then
  begin
    Status := UninstallProgressForm.StatusLabel;
    UninstallProgressForm.ProgressBar.Visible := False;
    UninstallProgressForm.CancelButton.Enabled := True;
    UninstallProgressForm.CancelButton.ModalResult := mrNone;
    UninstallProgressForm.CancelButton.OnClick := @GiveUpClick;
  end;
  Problem := CloseTheApp(Status, UninstallSilent);
  if Problem <> '' then
  begin
    { Who pressed Cancel knows: a message would only cover the question of the app. }
    if not GivenUp then
      SuppressibleMsgBox(Problem, mbError, MB_OK, IDOK);
    Window := OurWindow;
    if Window <> 0 then
      SetForegroundWindow(Window);
    Abort;
  end;
  if not UninstallSilent then
  begin
    UninstallProgressForm.CancelButton.Enabled := False;
    UninstallProgressForm.ProgressBar.Visible := True;
  end;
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
    CloseBeforeRemoving;
    RemoveFromPath;
    RegDeleteKeyIfEmpty(HKCU, StateKey);
    RegDeleteKeyIfEmpty(HKCU, OurKey);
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
