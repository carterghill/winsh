param(
    [Parameter(Mandatory)]
    [ValidateSet('amd64', 'arm64')]
    [string]$Architecture,
    [switch]$DownloadOnly
)

$ErrorActionPreference = 'Stop'
$repo = 'carterghill/winsh'
$api = "https://api.github.com/repos/$repo/releases"
$folder = Join-Path $env:LOCALAPPDATA 'Programs\winsh'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'winsh.lnk'
$registration = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\winsh.terminal_is1'

function Save-Setup($Release) {
    $version = $Release.tag_name.Substring(1)
    $name = "winsh-$version-$Architecture-setup.exe"
    $url = "https://github.com/$repo/releases/download/v$version/$name"
    $asset = @($Release.assets | Where-Object browser_download_url -CEQ $url)
    if ($asset.Count -ne 1) { throw "Missing $url" }
    $file = Join-Path $downloads $name
    curl.exe --fail --silent --show-error --location --proto '=https' --retry 2 --output $file $url
    if ($LASTEXITCODE -ne 0) { throw "Could not download $name" }
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $file).Hash
    if ("sha256:$hash" -ne $asset[0].digest) { throw "Missing or incorrect SHA-256 for $name" }
    Write-Host "Verified $name ($hash)"
    return $file
}

function Invoke-SilentSetup($File) {
    Write-Host "Running $File"
    $process = Start-Process -FilePath $File -ArgumentList '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-' -WindowStyle Hidden -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "$File exited with $($process.ExitCode)" }
}

function Get-UserPathEntries {
    [Environment]::GetEnvironmentVariable('Path', 'User') -split ';' | Where-Object { $_ }
}

function Assert-Installed($Version) {
    $entry = Get-ItemProperty -LiteralPath $registration
    if ($entry.DisplayVersion -ne $Version -or $entry.InstallLocation.TrimEnd('\') -ne $folder) {
        throw "Unexpected registration for winsh $Version"
    }
    foreach ($path in $shortcut, "$folder\winsh-terminal.exe", "$folder\unins000.exe") {
        if (!(Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing $path" }
    }
    $shell = "$folder\winsh.exe"
    # Releases before 0.2.0 did not add winsh to PATH.
    if ([version]$Version -ge [version]'0.2.0') {
        $entries = @(Get-UserPathEntries)
        if (@($entries -eq $folder).Count -ne 1) { throw 'Expected exactly one winsh PATH entry' }
        $env:Path = "$originalPath;" + ($entries -join ';')
        if ((Get-Command winsh.exe -CommandType Application).Source -ne $shell) {
            throw 'PATH did not resolve the installed shell'
        }
    }
    $actual = & $shell --version
    if ($LASTEXITCODE -ne 0 -or "$actual" -cne "winsh $Version") { throw "Unexpected version: $actual" }
    Write-Host "Verified winsh $Version"
}

function Assert-Clean {
    foreach ($path in $registration, $folder, $shortcut) {
        if (Test-Path -LiteralPath $path) { throw "Unexpected existing path: $path" }
    }
    if ((Get-UserPathEntries) -contains $folder) { throw 'Unexpected winsh PATH entry' }
}

function Test-Removal {
    Invoke-SilentSetup "$folder\unins000.exe"
    $env:Path = $originalPath
    Assert-Clean
    if (((Get-UserPathEntries) -join ';') -cne $initialUserPath) { throw 'User PATH changed after removal' }
    Write-Host 'Verified uninstall and cleanup'
}

if (!$DownloadOnly -and ($env:GITHUB_ACTIONS -ne 'true' -or $env:WINSH_RUNNER -ne 'github-hosted' -or
    $env:PROCESSOR_ARCHITECTURE -ne $Architecture)) {
    throw 'Installation requires a matching GitHub-hosted runner. Use -DownloadOnly locally.'
}
$downloads = New-Item -ItemType Directory -Force -Path "$PSScriptRoot\..\dist\installer-tests"
$latest = Invoke-RestMethod "$api/latest"
if ($latest.tag_name -cnotmatch '^v\d+\.\d+\.\d+$') { throw 'Expected a stable vX.Y.Z release' }
$version = [version]$latest.tag_name.Substring(1)
$previous = (Invoke-RestMethod "${api}?per_page=100") |
    Where-Object { !$_.draft -and !$_.prerelease -and $_.tag_name -cmatch '^v\d+\.\d+\.\d+$' -and
        [version]$_.tag_name.Substring(1) -lt $version } |
    Sort-Object { [version]$_.tag_name.Substring(1) } -Descending | Select-Object -First 1
if (!$previous) { throw "No previous stable release found for $version" }
$currentSetup = Save-Setup $latest
$previousSetup = Save-Setup $previous
if ($DownloadOnly) { return }

$originalPath = $env:Path
$initialUserPath = (Get-UserPathEntries) -join ';'
Assert-Clean
Write-Host 'Testing fresh installation'
Invoke-SilentSetup $currentSetup
Assert-Installed $version.ToString()
Test-Removal

Write-Host "Testing upgrade from $($previous.tag_name) to $version"
Invoke-SilentSetup $previousSetup
Assert-Installed $previous.tag_name.Substring(1)
Invoke-SilentSetup $currentSetup
Assert-Installed $version.ToString()
Test-Removal
