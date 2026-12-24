param([switch]$Watch, [switch]$Setup)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$architecture = 'x64'
$component = 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64'
if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64' -or $env:PROCESSOR_ARCHITEW6432 -eq 'ARM64') {
    $architecture = 'arm64'
    $component = 'Microsoft.VisualStudio.Component.VC.Tools.ARM64'
}
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'

function Get-WinshBuildEnvironment {
    if (!(Test-Path -LiteralPath $vswhere -PathType Leaf)) {
        throw 'Visual Studio Build Tools were not found.'
    }
    # -latest already returns one installation. Select-Object -First can
    # terminate vswhere early and leave LASTEXITCODE at -1 even on success.
    $installation = & $vswhere -latest -products '*' -requires $component -property installationPath
    if ($LASTEXITCODE -ne 0) { throw "vswhere failed with exit code $LASTEXITCODE." }
    if (!$installation) { throw "No complete installation provides the $architecture MSVC tools." }
    $developerCommand = Join-Path $installation 'Common7\Tools\VsDevCmd.bat'
    if (!(Test-Path -LiteralPath $developerCommand -PathType Leaf)) {
        throw "Missing developer environment at $developerCommand."
    }
    $entries = & $env:ComSpec /d /s /c "`"$developerCommand`" -no_logo -arch=$architecture -host_arch=$architecture >nul && set"
    if ($LASTEXITCODE -ne 0) { throw "Could not initialize $developerCommand." }
    $vars = @{}
    foreach ($entry in $entries) {
        $separator = $entry.IndexOf('=')
        if ($separator -gt 0) {
            $vars[$entry.Substring(0, $separator)] = $entry.Substring($separator + 1)
        }
    }
    if (!$vars.VCToolsInstallDir) { throw 'The developer environment did not provide MSVC tools.' }
    $linkerDirectory = Join-Path $vars.VCToolsInstallDir "bin\Host$architecture\$architecture"
    if (!(Test-Path -LiteralPath "$linkerDirectory\link.exe" -PathType Leaf)) {
        throw "The MSVC $architecture linker is missing."
    }
    if (!$vars.WindowsSdkDir -or !$vars.WindowsSDKVersion) { throw 'The Windows SDK is missing.' }
    $sdkVersion = $vars.WindowsSDKVersion.TrimEnd('\')
    $sdkLibrary = Join-Path $vars.WindowsSdkDir "Lib\$sdkVersion\um\$architecture\kernel32.lib"
    if (!(Test-Path -LiteralPath $sdkLibrary -PathType Leaf)) {
        throw "The Windows SDK libraries for $architecture are missing."
    }
    $vars.Path = "$linkerDirectory;$($vars.Path)"
    return $vars
}

try {
    $environment = Get-WinshBuildEnvironment
} catch {
    if (!$Setup) {
        throw "$($_.Exception.Message) Run .\setup.cmd to install the Windows build tools."
    }
    Write-Host $_.Exception.Message
    & (Join-Path $PSScriptRoot 'install-build-tools.ps1') -VsWhere $vswhere -Component $component
    $environment = Get-WinshBuildEnvironment
}
if ($Setup) {
    Write-Host "MSVC $architecture and Windows SDK $($environment.WindowsSDKVersion.TrimEnd('\')) are ready."
    return
}
foreach ($entry in $environment.GetEnumerator()) {
    [Environment]::SetEnvironmentVariable($entry.Key, $entry.Value, 'Process')
}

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
