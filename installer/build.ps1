# Makes the installer of Spotish with the latest NSH Setup, then installs and removes it (unless -SkipTest).
#   installer/build.ps1 -Folder out/Spotish -Version 1.2.3 -Output dist/spotish-windows-x86_64-setup.exe
param(
    [Parameter(Mandatory)][string] $Folder,
    [Parameter(Mandatory)][string] $Version,
    [Parameter(Mandatory)][string] $Output,
    # Installs Spotish for this user, and removes it again.
    [switch] $SkipTest
)
$ErrorActionPreference = 'Stop'

# In a scope of its own, since it has a parameter $Version too.
& ([scriptblock]::Create((Invoke-RestMethod https://huacnlee.github.io/nsh-setup/install.ps1)))
# By its path: an Inno Setup in PATH comes first.
$compiler = Join-Path $env:LOCALAPPDATA 'Programs\nsh-setup\ISCC.exe'

$Folder = (Resolve-Path -LiteralPath $Folder).Path
$Output = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Output)
$fileVersion = $Version -replace '[-+].*'
& $compiler /Q "/DFolder=$Folder" "/DVersion=$Version" "/DFileVersion=$fileVersion" `
    "/O$(Split-Path -Parent $Output)" "/F$([IO.Path]::GetFileNameWithoutExtension($Output))" (Join-Path $PSScriptRoot 'setup.iss')
if ($LASTEXITCODE -ne 0) { throw "The installer does not compile (exit code $LASTEXITCODE)." }
Get-Item -LiteralPath $Output
if ($SkipTest) { return }

$installed = Join-Path $env:LOCALAPPDATA 'Programs\Spotish'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Spotish.lnk'
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\dev.huacnlee.spotish_is1'
function Invoke-Setup([string] $Program, [string] $Log) {
    $process = Start-Process -FilePath $Program -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$Log`"" -PassThru -Wait
    if ($process.ExitCode -ne 0) {
        Get-Content -LiteralPath $Log -Tail 60
        throw "$Program ended with exit code $($process.ExitCode)."
    }
}
$log = Join-Path ([IO.Path]::GetTempPath()) 'spotish-setup.log'
Invoke-Setup $Output $log
foreach ($file in Get-ChildItem -LiteralPath $Folder -Recurse -File) {
    $copy = Join-Path $installed $file.FullName.Substring($Folder.Length + 1)
    if ((Get-FileHash -LiteralPath $copy).Hash -ne (Get-FileHash -LiteralPath $file.FullName).Hash) { throw "$copy differs." }
}
if (-not (Test-Path -LiteralPath $shortcut)) { throw "$shortcut is missing." }
if ((Get-ItemProperty -LiteralPath $entry).DisplayVersion -ne $Version) { throw 'Installed apps shows another version.' }

Invoke-Setup (Join-Path $installed 'unins000.exe') $log
foreach ($left in $installed, $shortcut, $entry) {
    if (Test-Path -LiteralPath $left) {
        Get-ChildItem -LiteralPath $left -Recurse -ErrorAction SilentlyContinue | Out-String | Write-Host
        throw "The uninstaller left $left."
    }
}
Write-Host "Installed and removed Spotish $Version."
