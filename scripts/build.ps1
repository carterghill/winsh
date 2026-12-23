param([switch]$Watch)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$architecture = 'x64'
$component = 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64'
if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64' -or $env:PROCESSOR_ARCHITEW6432 -eq 'ARM64') {
    $architecture = 'arm64'
    $component = 'Microsoft.VisualStudio.Component.VC.Tools.ARM64'
}
$prerequisites = 'Install or repair Visual Studio with the Desktop development with C++ workload, including MSVC build tools and a Windows SDK, then rerun this command.'
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
if (!(Test-Path -LiteralPath $vswhere -PathType Leaf)) {
    throw "Visual Studio C++ build tools were not found. $prerequisites"
}
$installation = & $vswhere -latest -products '*' -requires $component -property installationPath |
    Select-Object -First 1
if ($LASTEXITCODE -ne 0 -or !$installation) {
    throw "No complete Visual Studio installation with MSVC build tools was found. $prerequisites"
}
$developerCommand = Join-Path $installation 'Common7\Tools\VsDevCmd.bat'
if (!(Test-Path -LiteralPath $developerCommand -PathType Leaf)) {
    throw "The Visual Studio developer environment is missing. $prerequisites"
}
$environment = & $env:ComSpec /d /s /c "`"$developerCommand`" -no_logo -arch=$architecture -host_arch=$architecture >nul && set"
if ($LASTEXITCODE -ne 0) {
    throw "Could not initialize the Visual Studio developer environment. $prerequisites"
}
foreach ($entry in $environment) {
    $separator = $entry.IndexOf('=')
    if ($separator -gt 0) {
        [Environment]::SetEnvironmentVariable($entry.Substring(0, $separator), $entry.Substring($separator + 1), 'Process')
    }
}
if (!$env:VCToolsInstallDir) {
    throw "The Visual Studio developer environment did not provide MSVC build tools. $prerequisites"
}
$linkerDirectory = Join-Path $env:VCToolsInstallDir "bin\Host$architecture\$architecture"
if (!(Test-Path -LiteralPath (Join-Path $linkerDirectory 'link.exe') -PathType Leaf)) {
    throw "The MSVC $architecture linker is missing. $prerequisites"
}
$env:Path = "$linkerDirectory;$env:Path"

if ($Watch) {
    & (Join-Path $PSScriptRoot 'watch.ps1')
} else {
    Push-Location -LiteralPath $root
    try {
        & cargo build --locked --workspace --bins --release --target-dir target
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        Write-Host "Built `"$root\target\release\winsh-terminal.exe`" and `"$root\target\release\winsh.exe`"."
    } finally {
        Pop-Location
    }
}
