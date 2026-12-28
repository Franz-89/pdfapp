# Installs, uses and removes the Windows packages as a person would, on a machine that has nothing
# else of this repository. It changes the PATH and the registry of whoever runs it: it is for a
# machine that is thrown away afterwards.
#
#   test-packages.ps1 -Folder <where the installer and the zip are> -Other <installer of the other processor>
#
# Windows PowerShell 5.1, which every Windows has.
param(
    [Parameter(Mandatory)] [string] $Folder,
    [Parameter(Mandatory)] [string] $Other
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3

$setup = (Get-Item "$Folder\*-setup.exe").FullName
$zip = (Get-Item "$Folder\*.zip").FullName
$name = (Split-Path $zip -Leaf).Split('-')[0]
$appExe = "$name-desktop.exe"
# The names the installer uses: a test of the repository keeps these equal to those of the app.
$windowClass = 'PdfappWindow'
$uninstallKey = '{DFD7330A-9A24-4EFD-A0E6-9AD4FBB94C94}_is1'
$ourKey = '{DFD7330A-9A24-4EFD-A0E6-9AD4FBB94C94}'
$installed = "$env:LOCALAPPDATA\Programs\$name"
$bin = "$installed\bin"
$settings = "$env:APPDATA\$name"
$shortcut = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\$name.lnk"
$desktopIcon = "$([Environment]::GetFolderPath('Desktop'))\$name.lnk"
$work = "$env:TEMP\packages test $PID"
New-Item -ItemType Directory "$work\a folder" | Out-Null

function Say($text) { Write-Host "== $text" }
function Check($condition, $what) {
    if (-not $condition) { throw "FAILED: $what" }
    Write-Host "ok: $what"
}

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class Shell {
    [DllImport("shlwapi.dll", CharSet = CharSet.Unicode)]
    static extern int AssocQueryStringW(uint flags, int str, string assoc, string extra,
        StringBuilder result, ref uint size);
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    static extern int SHAssocEnumHandlers(string extra, int filter, out IEnumAssocHandlers handlers);

    [ComImport, Guid("973810ae-9599-4b88-9e4d-6ee98c9552da"),
     InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IEnumAssocHandlers {
        [PreserveSig] int Next(uint count,
            [MarshalAs(UnmanagedType.Interface)] out IAssocHandler handler, out uint fetched);
    }
    [ComImport, Guid("F04061AC-1659-4a3f-A954-775AA57FC083"),
     InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAssocHandler {
        [PreserveSig] int GetName([MarshalAs(UnmanagedType.LPWStr)] out string name);
    }

    // The program that opens this kind of file.
    public static string Default(string extension) {
        var result = new StringBuilder(2048);
        uint size = 2048;
        return AssocQueryStringW(0, 2, extension, "open", result, ref size) == 0
            ? result.ToString() : "";
    }

    // The programs offered by "Open with".
    public static string[] Offered(string extension) {
        var names = new List<string>();
        IEnumAssocHandlers handlers;
        Marshal.ThrowExceptionForHR(SHAssocEnumHandlers(extension, 0, out handlers));
        IAssocHandler handler;
        uint fetched;
        while (handlers.Next(1, out handler, out fetched) == 0 && fetched == 1) {
            string name;
            if (handler.GetName(out name) == 0) names.Add(name);
        }
        return names.ToArray();
    }
}
'@

# ----- The PATH, as it is written in the registry -----

function Get-UserPath {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
    if ($key.GetValueNames() -notcontains 'Path') { return 'absent' }
    $value = $key.GetValue('Path', $null, 'DoNotExpandEnvironmentNames')
    "$($key.GetValueKind('Path'))|$value"
}
function Set-UserPath($value, $kind) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
    if ($null -eq $value) { $key.DeleteValue('Path', $false) } else { $key.SetValue('Path', $value, $kind) }
}

# ----- Running things -----

# A new process with the PATH of a new terminal: that of the machine, then that of the person.
function Invoke-NewTerminal($command, $folder) {
    $info = New-Object System.Diagnostics.ProcessStartInfo "$env:SystemRoot\System32\cmd.exe", "/d /s /c `"$command`""
    $info.UseShellExecute = $false
    $info.WorkingDirectory = $folder
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.EnvironmentVariables['Path'] = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' +
        [Environment]::GetEnvironmentVariable('Path', 'User')
    $process = [System.Diagnostics.Process]::Start($info)
    $errors = $process.StandardError.ReadToEndAsync()
    $output = $process.StandardOutput.ReadToEndAsync()
    if (-not $process.WaitForExit(120000)) { $process.Kill(); throw "too long: $command" }
    [pscustomobject]@{ Code = $process.ExitCode; Output = $output.Result; Errors = $errors.Result }
}

# A document with much that can be made smaller: one page whose drawing is not compressed.
function New-Pdf($path) {
    $drawing = "0 0 m 100 100 l S`n" * 20000
    $objects = @(
        '<< /Type /Catalog /Pages 2 0 R >>',
        '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R >>',
        "<< /Length $($drawing.Length) >>`nstream`n$drawing`nendstream")
    $text = "%PDF-1.7`n"
    $offsets = @()
    for ($i = 0; $i -lt $objects.Count; $i++) {
        $offsets += $text.Length
        $text += "$($i + 1) 0 obj`n$($objects[$i])`nendobj`n"
    }
    $table = $text.Length
    $text += "xref`n0 $($objects.Count + 1)`n0000000000 65535 f `n"
    foreach ($offset in $offsets) { $text += "{0:0000000000} 00000 n `n" -f $offset }
    $text += "trailer`n<< /Size $($objects.Count + 1) /Root 1 0 R >>`nstartxref`n$table`n%%EOF`n"
    [IO.File]::WriteAllText($path, $text, [Text.Encoding]::ASCII)
}

# The tools, from a folder with a name with spaces.
function Test-CommandLine($command) {
    $folder = "$work\a folder"
    Remove-Item "$folder\*" -Recurse -Force
    New-Pdf "$folder\my document.pdf"
    Set-Content "$folder\pdfium.dll" 'not a library'
    $run = Invoke-NewTerminal "$command compress `"my document.pdf`"" $folder
    Check ($run.Code -eq 0) "compress ends with 0 $($run.Errors)"
    $result = @(Get-ChildItem $folder -Filter 'my document*.pdf' | Where-Object Name -ne 'my document.pdf')
    Check ($result.Count -eq 1) 'compress writes a new file beside the original'

    $run = Invoke-NewTerminal "$command compress --json `"my document.pdf`"" $folder
    Check ($run.Code -eq 0) '--json ends with 0'
    $json = $run.Output | ConvertFrom-Json
    Check (@($json.files).Count -eq 1) '--json says one file'

    # Draws the page: needs PDFium.
    $run = Invoke-NewTerminal "$command pdf-to-images `"my document.pdf`"" $folder
    Check ($run.Code -eq 0) "pdf-to-images ends with 0 $($run.Errors)"
    Check (@(Get-ChildItem $folder -Recurse -Filter '*.jpg').Count -eq 1) 'the page is drawn, not by the library beside it'

    # From PowerShell, and in a pipe.
    $script = "`$r = & '$($command.Trim('"'))' compress --json 'my document.pdf' | ConvertFrom-Json; " +
        "Write-Output `$r.files.Count; exit `$LASTEXITCODE"
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($script))
    $run = Invoke-NewTerminal "powershell -NoProfile -NonInteractive -OutputFormat Text -EncodedCommand $encoded" $folder
    Check ($run.Code -eq 0 -and $run.Output.Trim() -eq '1') "from PowerShell in a pipe: $($run.Output) $($run.Errors)"
    $run = Invoke-NewTerminal "$command --help | findstr compress" $folder
    Check ($run.Code -eq 0) '--help goes through a pipe'

    $run = Invoke-NewTerminal "$command compress missing.pdf" $folder
    Check ($run.Code -eq 1) "a file that fails ends with 1, not $($run.Code)"
    $run = Invoke-NewTerminal "$command compress --no-such-option x.pdf" $folder
    Check ($run.Code -eq 2) "a mistake in the command ends with 2, not $($run.Code)"
}

# ----- The app -----

function Get-App { @(Get-Process "$name-desktop" -ErrorAction SilentlyContinue) }

function Wait-Until($what, [scriptblock] $condition) {
    for ($i = 0; $i -lt 600; $i++) {
        if (& $condition) { Write-Host "ok: $what"; return }
        Start-Sleep -Milliseconds 100
    }
    throw "FAILED: $what"
}

# The names of everything a screen reader finds in the window of the app.
function Get-Names {
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $byClass = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ClassNameProperty, $windowClass)
    $window = $root.FindFirst([System.Windows.Automation.TreeScope]::Children, $byClass)
    if ($null -eq $window) { return }
    $window.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name }
}

function Test-Window($start, $program) {
    New-Pdf "$work\a folder\my document.pdf"
    Set-Content "$work\a folder\pdfium.dll" 'not a library'
    & $start "$work\a folder\my document.pdf"
    try {
        Wait-Until 'the window shows the file it was given' { @(Get-Names) -like '*my document*' }
    } catch {
        Write-Host "in the window: $(@(Get-Names) -join ' / ')"
        throw
    }
    Check ((Get-App).Path -eq $program) "the app that runs is $program"
    foreach ($process in @(Get-Process "$name*" -ErrorAction SilentlyContinue)) {
        $loaded = @($process.Modules | Where-Object ModuleName -eq 'pdfium.dll')
        foreach ($library in $loaded) {
            Check ($library.FileName -eq "$(Split-Path $program)\pdfium.dll") "$($process.Name) loads $($library.FileName)"
        }
    }
}

function Stop-App {
    foreach ($app in Get-App) { [void] $app.CloseMainWindow() }
    Wait-Until 'the app closes' { @(Get-App).Count -eq 0 }
}

# ----- Installing -----

function Invoke-Setup($program, $more) {
    $log = "$work\$([IO.Path]::GetRandomFileName()).log"
    $process = Start-Process $program -PassThru -ArgumentList (
        "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /LOG=`"$log`" $more")
    if (-not $process.WaitForExit(300000)) { $process.Kill(); throw "the installer does not end: $program" }
    if ($process.ExitCode -ne 0 -and (Test-Path $log)) { Get-Content $log -Tail 30 | Write-Host }
    [pscustomobject]@{ Code = $process.ExitCode; Log = $log }
}

function Install($more = '') {
    $run = Invoke-Setup $setup $more
    Check ($run.Code -eq 0) "the installer ends with 0, not $($run.Code)"
    $run
}

function Uninstall($more = '') {
    $run = Invoke-Setup "$installed\unins000.exe" $more
    Check ($run.Code -eq 0) "the uninstaller ends with 0, not $($run.Code)"
    # It goes on in a copy of itself, which removes the last files.
    try {
        Wait-Until 'the folder of the program is gone' { -not (Test-Path $installed) }
    } catch {
        Write-Host "left: $(@(Get-ChildItem $installed -Recurse -Force | ForEach-Object FullName) -join ', ')"
        throw
    }
}

function Get-Files($folder) {
    Get-ChildItem $folder -Recurse -File | ForEach-Object {
        "$($_.FullName.Substring($folder.Length + 1)) $((Get-FileHash $_.FullName).Hash)"
    } | Sort-Object
}

# The keys where the name appears, leaving out what Windows writes by itself about programs run.
function Get-RegistryMentions {
    $ownWindows = 'MuiCache|AppCompatFlags|FeatureUsage|UserAssist|RecentDocs|ComDlg32|\\bam\\|Tracing|RADAR|DirectInput|Compatibility Assistant|ApplicationAssociationToasts|JumplistData|TileProperties|\\UFH\\'
    $found = & reg.exe query HKCU\Software /s /f $name 2>$null
    @($found | Where-Object { $_ -like 'HKEY*' -and $_ -notmatch $ownWindows } | Sort-Object -Unique)
}

function Test-Nothing-Left {
    Check (-not (Test-Path $installed)) 'no files are left'
    Check (-not (Test-Path $shortcut)) 'no Start menu entry is left'
    Check (-not (Test-Path $desktopIcon)) 'no desktop icon is left'
    foreach ($key in "Classes\Applications\$appExe", "Microsoft\Windows\CurrentVersion\App Paths\$appExe",
        "Microsoft\Windows\CurrentVersion\Uninstall\$uninstallKey", $ourKey) {
        Check (-not (Test-Path "HKCU:\Software\$key")) "the key $key is gone"
    }
    # Folders of the machine may have the name too: only what is new counts.
    $left = @(Get-RegistryMentions | Where-Object { $mentionsBefore -notcontains $_ })
    Check ($left.Count -eq 0) "no registry entry is left $($left -join ', ')"
}

# ----- The test -----

Check (-not (Test-Path $installed)) 'the machine is clean'
$mentionsBefore = @(Get-RegistryMentions)
$before = @{}
foreach ($extension in '.pdf', '.jpg', '.jpeg', '.png') { $before[$extension] = [Shell]::Default($extension) }

# A PATH longer than 1,024 characters, with variables that must stay as they are written.
$long = '%USERPROFILE%\tools;%LOCALAPPDATA%\other tools;' + ((1..60 | ForEach-Object { "C:\folder number $_" }) -join ';')
Check ($long.Length -gt 1024) 'the PATH of the test is long'
Set-UserPath $long 'ExpandString'
$pathBefore = Get-UserPath

Say 'the installer of the other processor refuses'
$run = Invoke-Setup $Other ''
Check ($run.Code -ne 0) "it ends with $($run.Code)"
Check (-not (Test-Path $installed)) 'and installs nothing'

Say 'install'
$run = Install
Check ((Get-Content $run.Log -Raw) -match 'Administrative install mode: No') 'it installs for one person'
foreach ($file in $appExe, "$name-worker.exe", 'pdfium.dll', 'bin', "bin\$name.exe", 'LICENSE.txt',
    'README.txt', 'licenses\README.txt', 'licenses\PDFium\LICENSE.txt', 'unins000.exe') {
    Check (Test-Path "$installed\$file") "installed: $file"
}
Check (@(Get-ChildItem $bin).Count -eq 1) 'the folder on the PATH has the command line alone'
Check ((Get-UserPath) -ceq "ExpandString|$long;$bin") 'the PATH has one more folder and keeps its variables'
Check (Test-Path $shortcut) 'there is a Start menu entry'
Check (-not (Test-Path $desktopIcon)) 'there is no desktop icon'
$uninstall = Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$uninstallKey"
Check ($uninstall.Publisher -eq "The $name contributors") "publisher: $($uninstall.Publisher)"
Check ($uninstall.URLInfoAbout -like 'https://github.com/*') "address: $($uninstall.URLInfoAbout)"
Check ([bool] $uninstall.DisplayVersion) "version: $($uninstall.DisplayVersion)"
$appPath = (Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\App Paths\$appExe").'(default)'
Check ($appPath -eq "$installed\$appExe") 'App Paths names the app'
foreach ($extension in $before.Keys) {
    Check (@([Shell]::Offered($extension)) -contains "$installed\$appExe") "`"Open with`" offers the app for $extension"
    Check ([Shell]::Default($extension) -eq $before[$extension]) "the program of $extension has not changed"
}
$run = Invoke-NewTerminal "where $name" $work
Check ($run.Output.Trim() -eq "$bin\$name.exe") "a new terminal finds $name in $($run.Output.Trim())"
Test-CommandLine $name

Say 'found by Win+R'
# Win+R asks Explorer for a name. Asked from here, a process with the rights of an administrator,
# Windows may not find a name that is registered for one person: then this is not tried, and only
# the registry entry checked above tells.
try {
    Start-Process $appExe
    Wait-Until 'the app is found by its name' { @(Get-Names).Count -gt 0 }
    Check ((Get-App).Path -eq "$installed\$appExe") 'it is the installed one'
    Stop-App
} catch [InvalidOperationException] {
    Write-Host "NOT TRIED: $($_.Exception.Message)"
}

Say 'installing while a command runs changes nothing'
$files = Get-Files $installed
$info = New-Object System.Diagnostics.ProcessStartInfo "$bin\$name.exe", 'unlock --password-stdin waiting.pdf'
$info.UseShellExecute = $false
$info.RedirectStandardInput = $true
$info.RedirectStandardError = $true
$waiting = [System.Diagnostics.Process]::Start($info)
Start-Sleep -Seconds 1
$run = Invoke-Setup $setup ''
Check ($run.Code -ne 0) "the installer ends with $($run.Code)"
Check (-not $waiting.HasExited) 'the command is not killed'
Check (-not (Compare-Object $files (Get-Files $installed))) 'every file is as before'
$waiting.StandardInput.Close()
Check ($waiting.WaitForExit(30000)) 'the command ends'

Say 'install again over it with the app open'
Test-Window { param($file) Start-Process $shortcut -ArgumentList "`"$file`"" } "$installed\$appExe"
$null = Install '/TASKS="addtopath,desktopicon"'
Check (@(Get-App).Count -eq 0) 'the app was closed'
Check ((Get-UserPath) -ceq "ExpandString|$long;$bin") 'the PATH has the folder once'
Check (Test-Path $desktopIcon) 'the desktop icon is there when asked for'
Check (-not (Compare-Object ($files -notlike 'unins*') (@(Get-Files $installed) -notlike 'unins*'))) 'the files are whole'

Say 'uninstall with the app open'
Test-Window { param($file) Start-Process $shortcut -ArgumentList "`"$file`"" } "$installed\$appExe"
New-Item -ItemType Directory $settings -Force | Out-Null
if (-not (Test-Path "$settings\settings.json")) { Set-Content "$settings\settings.json" '{}' }
Uninstall
Check (@(Get-App).Count -eq 0) 'the app was closed'
Check (Test-Path "$settings\settings.json") 'the settings are kept'
Check ((Get-UserPath) -ceq $pathBefore) 'the PATH is as before, character by character'
Test-Nothing-Left

Say 'a PATH changed by the person afterwards'
$null = Install
Set-UserPath "$long;$bin;C:\added later" 'ExpandString'
Uninstall '/DELETESETTINGS'
Check ((Get-UserPath) -ceq "ExpandString|$long;C:\added later") 'only our folder is taken away'
# The uninstaller may still be at it when the folder of the program is already gone.
Wait-Until 'the settings are deleted when asked' { -not (Test-Path $settings) }
Test-Nothing-Left

foreach ($case in @(
        @{ Value = 'C:\one;C:\two;'; Kind = 'String' },
        @{ Value = ''; Kind = 'ExpandString' },
        @{ Value = $null; Kind = 'ExpandString' })) {
    Say "a PATH that is <$($case.Value)> ($($case.Kind))"
    Set-UserPath $case.Value $case.Kind
    $start = Get-UserPath
    $null = Install
    Check ((Get-UserPath) -like "*$bin*") 'the folder is added'
    $null = Install
    Check (@((Get-UserPath) -split ';' | Where-Object { $_ -like "*$bin" }).Count -eq 1) 'once'
    Uninstall
    Check ((Get-UserPath) -ceq $start) "the PATH is as before: $(Get-UserPath)"
}

Say 'without the PATH'
Set-UserPath $long 'ExpandString'
$null = Install '/TASKS=""'
Check ((Get-UserPath) -ceq $pathBefore) 'the PATH is not touched'
Uninstall
Test-Nothing-Left

Say 'what stands in the way of the installer'
$null = Install
$files = Get-Files $installed

# Read-only files are replaced and removed like the others.
Set-ItemProperty "$installed\pdfium.dll" IsReadOnly $true
$null = Install
Check (-not (Compare-Object ($files -notlike 'unins*') (@(Get-Files $installed) -notlike 'unins*'))) 'a read-only library is replaced'

$held = [IO.File]::Open("$installed\licenses\README.txt", 'Open', 'Read', 'Read')
$run = Invoke-Setup $setup ''
Check ($run.Code -ne 0) "with a licence text held it ends with $($run.Code)"
Check ((Get-Content $run.Log -Raw) -match 'README\.txt') 'and says which file'
$held.Close()

# An app that does not answer: the installer says so and does not wait for it.
Add-Type -Namespace Test -Name Native -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("ntdll.dll")] public static extern int NtSuspendProcess(System.IntPtr process);
[System.Runtime.InteropServices.DllImport("ntdll.dll")] public static extern int NtResumeProcess(System.IntPtr process);
'@
Test-Window { param($file) Start-Process $shortcut -ArgumentList "`"$file`"" } "$installed\$appExe"
$app = Get-App
[void] [Test.Native]::NtSuspendProcess($app.Handle)
$time = [Diagnostics.Stopwatch]::StartNew()
$run = Invoke-Setup $setup ''
Check ($run.Code -ne 0) "with the app hung it ends with $($run.Code) after $([int] $time.Elapsed.TotalSeconds) s"
Check ($time.Elapsed.TotalSeconds -lt 60) 'and soon'
[void] [Test.Native]::NtResumeProcess($app.Handle)
Wait-Until 'the app answers again and closes' { Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue; @(Get-App).Count -eq 0 }

# A newer version is not replaced without a yes.
$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$uninstallKey"
$version = (Get-ItemProperty $key).DisplayVersion
Set-ItemProperty $key DisplayVersion '99.0.0'
$run = Invoke-Setup $setup ''
Check ($run.Code -ne 0) "over a newer version it ends with $($run.Code)"
Set-ItemProperty $key DisplayVersion $version

$run = Invoke-Setup $setup "/DIR=`"$work\another folder`""
Check ($run.Code -ne 0) "into another folder it ends with $($run.Code)"
Check (-not (Test-Path "$work\another folder")) 'and makes no second copy'

# What a stopped setup or an earlier version left goes away.
foreach ($left in 'is-AB12C.tmp', 'bin\is-CD34E.tmp', 'licenses\gone-1.0.txt') { Set-Content "$installed\$left" 'left' }
$null = Install
foreach ($left in 'is-AB12C.tmp', 'bin\is-CD34E.tmp', 'licenses\gone-1.0.txt') {
    Check (-not (Test-Path "$installed\$left")) "gone: $left"
}

Say 'a copy run from another folder is not closed'
$portableFolder = "$work\a copy"
New-Item -ItemType Directory $portableFolder | Out-Null
& "$env:SystemRoot\System32\tar.exe" -xf $zip -C $portableFolder
$copy = (Get-Item "$portableFolder\*").FullName
Test-Window { param($file) Start-Process "$copy\$appExe" -ArgumentList "`"$file`"" } "$copy\$appExe"
$null = Install
Check (@(Get-App).Count -eq 1) 'the copy is still running after an update'
Stop-App
Uninstall
Test-Nothing-Left

Say 'a setup stopped half way, then installed again'
New-Item -ItemType Directory $installed -Force | Out-Null
Set-Content "$installed\unins000.exe" 'left'
Set-Content "$installed\unins000.dat" 'left'
$null = Install
Check (-not (Test-Path "$installed\unins001.exe")) 'there is one uninstaller'
Uninstall
Test-Nothing-Left

Say 'the zip'
$unzipped = "$work\unpacked here"
New-Item -ItemType Directory $unzipped | Out-Null
& "$env:SystemRoot\System32\tar.exe" -xf $zip -C $unzipped
Check ($LASTEXITCODE -eq 0) 'it unpacks'
$portable = (Get-Item "$unzipped\*").FullName
Test-CommandLine "`"$portable\bin\$name.exe`""
Test-Window { param($file) Start-Process "$portable\$appExe" -ArgumentList "`"$file`"" } "$portable\$appExe"
Stop-App

# A `bin` folder of the person: the command line does not take a worker found above it.
New-Item -ItemType Directory "$work\home\bin" | Out-Null
Copy-Item "$portable\bin\$name.exe" "$work\home\bin"
Copy-Item "$portable\$name-worker.exe", "$portable\pdfium.dll" "$work\home"
New-Pdf "$work\home\x.pdf"
$run = Invoke-NewTerminal "`"$work\home\bin\$name.exe`" compress x.pdf" "$work\home"
Check ($run.Code -eq 1) "a worker left above a bin folder is not run: $($run.Code)"

Say 'the zip in a folder that cannot be written'
$me = [Security.Principal.WindowsIdentity]::GetCurrent().Name
& icacls.exe $portable /deny "${me}:(OI)(CI)(WD,AD,DC)" | Out-Null
$refused = $false
try { Set-Content "$portable\new.txt" 'x' } catch { $refused = $true }
Check $refused 'it cannot be written'
Test-CommandLine "`"$portable\bin\$name.exe`""
Test-Window { param($file) Start-Process "$portable\$appExe" -ArgumentList "`"$file`"" } "$portable\$appExe"
Stop-App
& icacls.exe $portable /remove:d $me | Out-Null
Check ((Get-UserPath) -ceq $pathBefore) 'the zip does not touch the PATH'
Check (@(Get-RegistryMentions | Where-Object { $mentionsBefore -notcontains $_ }).Count -eq 0) 'nor writes in the registry'
Say 'everything passed'
