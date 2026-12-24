param([string]$VsWhere, [string]$Component)

$ErrorActionPreference = 'Stop'
$components = "--add Microsoft.VisualStudio.Workload.VCTools --add $Component --add Microsoft.VisualStudio.Component.Windows11SDK.26100"
$options = "--passive --norestart $components"

# WinGet treats an installed package as an upgrade, so use the VS installer
# to add individual components to an existing Build Tools 2022 instance.
if (Test-Path -LiteralPath $VsWhere -PathType Leaf) {
    $existing = & $VsWhere -latest -products Microsoft.VisualStudio.Product.BuildTools -version '[17.0,18.0)' -property installationPath
    if ($LASTEXITCODE -ne 0) { throw "vswhere failed with exit code $LASTEXITCODE." }
}
if ($existing) {
    Write-Host "Adding the C++ tools and Windows SDK to $existing"
    $installer = Join-Path (Split-Path -Parent $VsWhere) 'setup.exe'
    $arguments = 'modify --installPath "{0}" {1}' -f $existing, $options
    $process = Start-Process -FilePath $installer -ArgumentList $arguments -Verb RunAs -WindowStyle Hidden -Wait -PassThru
    $status = $process.ExitCode
} else {
    if (!(Get-Command winget.exe -CommandType Application -ErrorAction SilentlyContinue)) {
        throw 'WinGet is missing. Install App Installer from the Microsoft Store, then rerun .\setup.cmd.'
    }
    Write-Host 'Installing Visual Studio Build Tools 2022 and the Windows SDK with WinGet.'
    & winget.exe install --exact --id Microsoft.VisualStudio.2022.BuildTools --source winget --override "--wait $options"
    $status = $LASTEXITCODE
}
if ($status -eq 3010) { throw 'Restart Windows to finish installing the build tools, then rerun .\setup.cmd.' }
if ($status -ne 0) { throw "Build Tools installation failed with exit code $status." }
