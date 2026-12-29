# Gets the command line of Axe.Windows (MIT, by Microsoft), which looks for faults of accessibility in
# a window. Only the tests use it. The archive is known by its hash: to go to another version, change
# both lines.
#
# Only with .NET: the commands of PowerShell for this are missing when another version of it starts
# the tests.
param([Parameter(Mandatory)][string]$Folder)

$ErrorActionPreference = 'Stop'
$version = '2.4.2'
$hash = 'AECA43F41C89B3FFB1DB84011539E609ECD7CB3BADD6E78FADA2ADA327D10A64'
$address = "https://github.com/microsoft/axe-windows/releases/download/v$version/AxeWindowsCLI-$version.zip"

Add-Type -AssemblyName System.IO.Compression.FileSystem
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$archive = "$Folder\axe-windows.zip"
$place = "$Folder\$version"
[IO.Directory]::CreateDirectory($Folder) | Out-Null
(New-Object Net.WebClient).DownloadFile($address, $archive)
$found = [Security.Cryptography.SHA256]::Create().ComputeHash([IO.File]::ReadAllBytes($archive))
if ([BitConverter]::ToString($found).Replace('-', '') -ne $hash) {
    [IO.File]::Delete($archive)
    throw 'The archive of Axe.Windows is not the one that was chosen.'
}
[IO.Compression.ZipFile]::ExtractToDirectory($archive, $place)
[IO.File]::Delete($archive)
