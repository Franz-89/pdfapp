# Goes through the wizard and the uninstaller as a person would, with the app at work, and keeps
# a picture of every step. For a machine that is thrown away, like test-packages.ps1.
#
#   test-wizard.ps1 -Folder <where the installer is> -Other <installer of the other processor> -Pictures <folder>
param(
    [Parameter(Mandatory)] [string] $Folder,
    [Parameter(Mandatory)] [string] $Other,
    [Parameter(Mandatory)] [string] $Pictures
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3

$setup = (Get-Item "$Folder\*-setup.exe").FullName
$name = (Split-Path $setup -Leaf).Split('-')[0]
$installed = "$env:LOCALAPPDATA\Programs\$name"
$windowClass = 'PdfappWindow'
$uninstallKey = '{DFD7330A-9A24-4EFD-A0E6-9AD4FBB94C94}_is1'
$work = "$env:TEMP\wizard test $PID"
New-Item -ItemType Directory $work, $Pictures -Force | Out-Null

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing, System.Windows.Forms

# A machine where nothing is installed, whatever an earlier test left.
if (Test-Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$uninstallKey") {
    Start-Process "$installed\unins000.exe" -ArgumentList '/VERYSILENT /SUPPRESSMSGBOXES' -Wait
}
Start-Sleep -Seconds 3
if (Test-Path $installed) { Remove-Item $installed -Recurse -Force }

function Check($condition, $what) {
    if (-not $condition) { Take 'failed'; throw "FAILED: $what" }
    Write-Host "ok: $what"
}

# Nothing of the machine's in the pictures.
(New-Object -ComObject Shell.Application).MinimizeAll()
# A new machine may have the Start menu open, over everything.
Stop-Process -Name StartMenuExperienceHost, SearchHost -Force -ErrorAction SilentlyContinue

$script:number = 0
function Take($what) {
    Start-Sleep -Milliseconds 700
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = New-Object System.Drawing.Bitmap $area.Width, $area.Height
    $drawing = [System.Drawing.Graphics]::FromImage($picture)
    $drawing.CopyFromScreen(0, 0, 0, 0, $picture.Size)
    $script:number++
    $picture.Save(("{0}\{1:00}-{2}.png" -f $Pictures, $script:number, $what))
    $drawing.Dispose(); $picture.Dispose()
}

# ----- Finding and pressing -----

# The windows of the installer and of the uninstaller, which run in a copy of themselves.
function Get-SetupElements {
    $ids = @(Get-Process | Where-Object { $_.Name -like '*-setup*' -or $_.Name -like 'unins*' -or $_.Name -like '_iu*' -or $_.Name -like '_unins*' } |
        ForEach-Object Id)
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    foreach ($window in $root.FindAll('Children', [System.Windows.Automation.Condition]::TrueCondition)) {
        if ($ids -notcontains $window.Current.ProcessId) { continue }
        $window
        $window.FindAll('Descendants', [System.Windows.Automation.Condition]::TrueCondition)
    }
}
function Get-AppElements {
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $byClass = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ClassNameProperty, $windowClass)
    foreach ($window in $root.FindAll('Children', $byClass)) {
        $window.FindAll('Descendants', [System.Windows.Automation.Condition]::TrueCondition)
    }
}

function Find($from, [scriptblock] $which) {
    # A window that goes away while it is read is looked at again the next time.
    try { $elements = @(& $from) } catch { return $null }
    $elements | Where-Object { try { & $which $_.Current } catch { $false } } | Select-Object -First 1
}

function Wait-Element($what, $from, [scriptblock] $which, $seconds = 60) {
    $end = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $end) {
        $found = Find $from $which
        if ($null -ne $found) { return $found }
        Start-Sleep -Milliseconds 300
    }
    Take 'not-found'
    Write-Host "there: $(@(& $from | ForEach-Object { $_.Current.Name }) -join ' / ')"
    throw "FAILED: not found: $what"
}

# A button by one of its names, in any of the two languages.
function Press($from, [string[]] $names, $seconds = 60) {
    $button = Wait-Element "button $($names -join '|')" $from {
        param($e) $e.ControlType -eq [System.Windows.Automation.ControlType]::Button -and
            $e.IsEnabled -and $names -contains $e.Name.Replace('&', '').TrimEnd(' ', '>')
    }.GetNewClosure() $seconds
    $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
}
function Has-Text($from, $pattern) {
    $null -ne (Find $from { param($e) $e.Name -like $pattern }.GetNewClosure())
}

# ----- The app at work -----

# Many pages that take long to draw, in a small file.
function New-LongPdf($path, $pages) {
    $drawing = "0 0 m 100 100 200 0 300 300 c S`n" * 20000
    $kids = (0..($pages - 1) | ForEach-Object { "$($_ + 4) 0 R" }) -join ' '
    $text = New-Object Text.StringBuilder "%PDF-1.7`n"
    $offsets = New-Object Collections.Generic.List[int]
    $add = {
        param($body)
        $offsets.Add($text.Length)
        [void] $text.Append("$($offsets.Count) 0 obj`n$body`nendobj`n")
    }
    & $add '<< /Type /Catalog /Pages 2 0 R >>'
    & $add "<< /Type /Pages /Kids [$kids] /Count $pages >>"
    & $add "<< /Length $($drawing.Length) >>`nstream`n$drawing`nendstream"
    for ($i = 0; $i -lt $pages; $i++) { & $add '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 3 0 R >>' }
    $table = $text.Length
    [void] $text.Append("xref`n0 $($offsets.Count + 1)`n0000000000 65535 f `n")
    foreach ($offset in $offsets) { [void] $text.Append(("{0:0000000000} 00000 n `n" -f $offset)) }
    [void] $text.Append("trailer`n<< /Size $($offsets.Count + 1) /Root 1 0 R >>`nstartxref`n$table`n%%EOF`n")
    [IO.File]::WriteAllText($path, $text.ToString(), [Text.Encoding]::ASCII)
}

function Get-App { @(Get-Process "$name-desktop" -ErrorAction SilentlyContinue) }

function Use-App($id) {
    $element = Wait-Element $id { Get-AppElements } { param($e) $e.AutomationId -eq $id -and $e.IsEnabled }.GetNewClosure()
    $element.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
}

function Set-AppWindow($state) {
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $byClass = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ClassNameProperty, $windowClass)
    $window = $root.FindFirst('Children', $byClass)
    $window.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern).SetWindowVisualState($state)
}

function Start-Work($language) {
    New-LongPdf "$work\long.pdf" 3000
    Start-Process "$installed\$name-desktop.exe" -ArgumentList "--lang $language `"$work\long.pdf`""
    Use-App 'tool.pdf-to-images'
    Use-App 'start'
    Start-Sleep -Seconds 2
}

$stopWork = @('Stop', 'Interrompi', 'Ferma')
$question = @('Stop the work in progress?*', '*lavoro in corso?*', '*operazione in corso?*')
function Test-Question {
    foreach ($pattern in $question) { if (Has-Text { Get-AppElements } $pattern) { return $true } }
    $false
}

$next = @('Next', 'Avanti', 'Install', 'Installa')
$cancel = @('Cancel', 'Annulla')
$ok = @('OK')

# Presses on to the page that asks to close the app.
function Go-ToInstall($language) {
    Start-Process $setup -ArgumentList "/LANG=$language /NORESTART"
    for ($i = 0; $i -lt 8; $i++) {
        if (Has-Text { Get-SetupElements } "*$name*") {
            $asking = Find { Get-SetupElements } { param($e) $e.Name -like '*will now be closed*' -or $e.Name -like '*verr* chiuso*' }
            if ($null -ne $asking) { return }
        }
        Take "wizard-$language"
        Press { Get-SetupElements } $next
        Start-Sleep -Seconds 1
    }
}

# ----- Installing for the first time -----

foreach ($language in 'en', 'it') {
    Start-Process $Other -ArgumentList "/LANG=$language"
    [void] (Wait-Element 'the other processor' { Get-SetupElements } { param($e) $e.Name -like '*arm64*' -or $e.Name -like '*x64*' })
    Take "wrong-processor-$language"
    Press { Get-SetupElements } $ok
}

Start-Process $setup -ArgumentList '/LANG=en /NORESTART'
for ($i = 0; $i -lt 8 -and $null -eq (Find { Get-SetupElements } { param($e) $e.Name.Replace('&', '') -eq 'Finish' }); $i++) {
    Take 'first-en'
    Press { Get-SetupElements } $next
    Start-Sleep -Seconds 3
}
Take 'last-page-offers-the-app'
Press { Get-SetupElements } @('Finish')
for ($i = 0; $i -lt 100 -and @(Get-App).Count -eq 0; $i++) { Start-Sleep -Milliseconds 200 }
Check (@(Get-App).Count -eq 1) 'the last page opens the app'
Get-App | Stop-Process -Force

# ----- Updating with work running -----

foreach ($language in 'en', 'it') {
    Start-Work $language
    Go-ToInstall $language
    Take "asks-to-close-$language"
    Press { Get-SetupElements } $ok
    Start-Sleep -Seconds 3
    Take "waits-with-the-question-$language"
    Check (Test-Question) 'the app asks'
    Start-Sleep -Seconds 20
    # The wizard itself, with the app out of the way for a moment.
    Set-AppWindow 'Minimized'
    Take "wizard-waiting-$language"
    Set-AppWindow 'Normal'
    Check (Has-Text { Get-SetupElements } $(if ($language -eq 'en') { '*is still open*' } else { '*ancora aperto*' })) 'still waiting after 20 s'
    Press { Get-SetupElements } $cancel
    Start-Sleep -Seconds 2
    Take "cancelled-$language"
    Check (@(Get-App).Count -eq 1) 'the app still works'
    Press { Get-SetupElements } @('Back', 'Indietro')
    Press { Get-SetupElements } $next
    Press { Get-SetupElements } $ok
    Start-Sleep -Seconds 2
    Press { Get-AppElements } $stopWork
    [void] (Wait-Element 'the end' { Get-SetupElements } { param($e) @('Finish', 'Fine') -contains $e.Name.Replace('&', '') } 90)
    Take "done-$language"
    Press { Get-SetupElements } @('Finish', 'Fine')
    Start-Sleep -Seconds 3
    Get-App | Stop-Process -Force
}

# ----- Uninstalling with work running -----

$yes = @('Yes', 'S' + [char] 0x00EC)
Start-Work 'en'
Start-Process "$installed\unins000.exe"
[void] (Wait-Element 'are you sure' { Get-SetupElements } { param($e) $e.Name -like '*completely remove*' -or $e.Name -like '*rimuovere completamente*' })
Take 'are-you-sure'
Check ((@(Get-App).Count -eq 1) -and -not (Test-Question)) 'nothing is asked of the app before the yes'
Press { Get-SetupElements } $yes
Press { Get-SetupElements } $ok
Start-Sleep -Seconds 3
Take 'uninstall-waits-with-the-question'
Check (Test-Question) 'the app asks'
Start-Sleep -Seconds 20
Set-AppWindow 'Minimized'
Take 'uninstall-waiting'
Set-AppWindow 'Normal'
Press { Get-SetupElements } $cancel
Start-Sleep -Seconds 2
Take 'uninstall-cancelled'
Check ($null -eq (Find { Get-SetupElements } { param($e) $e.Name -eq 'OK' })) 'no message covers the question'
Check (Test-Path "$installed\$name-desktop.exe") 'nothing was removed'
Check (Test-Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$uninstallKey") 'it is still installed'

Start-Process "$installed\unins000.exe"
Press { Get-SetupElements } $yes
Press { Get-SetupElements } $ok
Start-Sleep -Seconds 2
Press { Get-AppElements } $stopWork
# Keeping the settings, if there are some.
for ($i = 0; $i -lt 300 -and (Test-Path "$installed"); $i++) {
    $keep = Find { Get-SetupElements } { param($e) @('No', 'OK') -contains $e.Name.Replace('&', '') -and $e.ControlType -eq [System.Windows.Automation.ControlType]::Button }
    if ($null -ne $keep) {
        Take 'uninstall-end'
        $keep.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    }
    Start-Sleep -Milliseconds 500
}
Start-Sleep -Seconds 3
$last = Find { Get-SetupElements } { param($e) $e.Name -eq 'OK' }
if ($null -ne $last) { Take 'uninstalled'; Press { Get-SetupElements } $ok }
Check (-not (Test-Path $installed)) 'it is uninstalled'
Write-Host '== the wizard passed'
