$ErrorActionPreference = 'Stop'
# npm can pass PowerShell 7's module path to Windows PowerShell, hiding Get-FileHash.
Import-Module "$PSHOME\Modules\Microsoft.PowerShell.Utility\Microsoft.PowerShell.Utility.psd1"
Set-Location (Join-Path $PSScriptRoot '..')

function Assert-WinshVersionInfo([string]$Path, [string]$Version) {
    $info = (Get-Item -LiteralPath $Path).VersionInfo
    # Inno Setup pads its version strings with spaces.
    if (([string]$info.ProductName).Trim() -cne 'Winsh' -or
        ([string]$info.ProductVersion).Trim() -cne $Version -or
        ([string]$info.FileVersion).Trim() -cne $Version -or
        [string]::IsNullOrWhiteSpace($info.FileDescription)) {
        throw "Expected Winsh $Version metadata in $Path. Found $info"
    }
}

$compiler = (Get-Command ISCC.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1).Source
if (-not $compiler) {
    $compiler = @(
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    ) | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
}
if (-not $compiler) {
    throw 'Install Inno Setup 6 with "winget install --exact --id JRSoftware.InnoSetup --scope user", or add ISCC.exe to PATH.'
}

$metadata = cargo metadata --locked --no-deps --format-version 1
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$shell = ($metadata | ConvertFrom-Json).packages | Where-Object name -eq 'winsh'
# Ordinary version bumps leave this unchanged. The same installer script
# supplies the full installer and the executable-free copy carried by winsh.
$revision = (Get-FileHash -Algorithm SHA256 -LiteralPath 'windows\installer.iss').Hash
$targets = @(
    @{ Name = 'amd64'; Triple = 'x86_64-pc-windows-msvc'; InnoArch = 'x64os' }
    @{ Name = 'arm64'; Triple = 'aarch64-pc-windows-msvc'; InnoArch = 'arm64' }
)
foreach ($target in $targets) {
    Write-Host "Building winsh for $($target.Name)"
    $defines = @("/DAppVersion=$($shell.version)", "/DAppArch=$($target.Name)",
        "/DRustTarget=$($target.Triple)", "/DInnoArch=$($target.InnoArch)", "/DSetupRevision=$revision")
    $out = New-Item -ItemType Directory -Force -Path "target\$($target.Triple)\setup"
    & $compiler @defines /DIntegrationOnly "/O$($out.FullName)" /Frefresh 'windows\installer.iss'
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    try {
        $env:WINSH_SETUP_REFRESH = Join-Path $out.FullName 'refresh.exe'
        $env:WINSH_SETUP_REVISION = $revision
        Assert-WinshVersionInfo $env:WINSH_SETUP_REFRESH $shell.version
        cargo build --locked --workspace --bins --release --target $target.Triple --target-dir target
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    } finally {
        Remove-Item Env:WINSH_SETUP_REFRESH, Env:WINSH_SETUP_REVISION
    }

    New-Item -ItemType Directory -Force -Path dist | Out-Null
    foreach ($program in 'winsh', 'winsh-terminal') {
        $asset = "dist\$program-$($shell.version)-$($target.Name).exe"
        Copy-Item -LiteralPath "target\$($target.Triple)\release\$program.exe" -Destination $asset -Force
        Assert-WinshVersionInfo $asset $shell.version
    }
    & $compiler @defines 'windows\installer.iss'
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Assert-WinshVersionInfo "dist\winsh-$($shell.version)-$($target.Name)-setup.exe" $shell.version
}
