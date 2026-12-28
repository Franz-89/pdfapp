# Gets the command line of Axe.Windows (MIT, by Microsoft), which looks for faults of accessibility in
# a window. Only the tests use it. The archive is known by its hash: to go to another version, change
# both lines.
param([Parameter(Mandatory)][string]$Folder)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$version = '2.4.2'
$hash = 'AECA43F41C89B3FFB1DB84011539E609ECD7CB3BADD6E78FADA2ADA327D10A64'

$archive = Join-Path $Folder 'axe-windows.zip'
New-Item -ItemType Directory -Force $Folder | Out-Null
Invoke-WebRequest -UseBasicParsing -TimeoutSec 120 -OutFile $archive `
    "https://github.com/microsoft/axe-windows/releases/download/v$version/AxeWindowsCLI-$version.zip"
if ((Get-FileHash $archive -Algorithm SHA256).Hash -ne $hash) {
    Remove-Item $archive
    throw 'The archive of Axe.Windows is not the one that was chosen.'
}
Expand-Archive -Force $archive (Join-Path $Folder $version)
Remove-Item $archive
