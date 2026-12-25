param(
    [ValidatePattern('^[0-9]+\.[0-9]+\.[0-9]+$')]
    [string]$Version
)

$ErrorActionPreference = 'Stop'
Import-Module "$PSHOME\Modules\Microsoft.PowerShell.Utility\Microsoft.PowerShell.Utility.psd1"
Set-Location (Join-Path $PSScriptRoot '..')

$repo = 'carterghill/winsh'
$homePage = "https://github.com/$repo"
$endpoint = if ($Version) { "tags/v$Version" } else { 'latest' }
$release = Invoke-RestMethod "https://api.github.com/repos/$repo/releases/$endpoint"
if ($release.draft -or $release.prerelease -or $release.tag_name -cnotmatch '^v([0-9]+\.[0-9]+\.[0-9]+)$') {
    throw 'Expected a published stable release tagged vX.Y.Z.'
}
$Version = $Matches[1]
$id = 'carterghill.winsh'
$schema = '1.10.0'
$header = @"
PackageIdentifier: $id
PackageVersion: $Version
"@

# Check the public downloads independently of the local build and GitHub API.
$installers = foreach ($arch in 'amd64', 'arm64') {
    $name = "winsh-$Version-$arch-setup.exe"
    $asset = @($release.assets | Where-Object name -CEQ $name)
    $url = "$homePage/releases/download/v$Version/$name"
    if ($asset.Count -ne 1 -or $asset[0].browser_download_url -cne $url) {
        throw "Missing or unexpected asset URL for $name"
    }
    $temp = New-TemporaryFile
    try {
        curl.exe --fail --silent --show-error --location --proto '=https' --output $temp.FullName $url
        if ($LASTEXITCODE -ne 0) { throw "Download failed for $name" }
        $hash = (Get-FileHash -LiteralPath $temp.FullName -Algorithm SHA256).Hash
        if ("sha256:$hash" -ne $asset[0].digest) { throw "Missing or mismatched GitHub digest for $name" }
        Write-Host "$name SHA256 $hash"
    } finally {
        Remove-Item -LiteralPath $temp.FullName
    }
    $architecture = if ($arch -eq 'amd64') { 'x64' } else { 'arm64' }
    @"
- Architecture: $architecture
  InstallerUrl: $url
  InstallerSha256: $hash
"@
}

$folder = "dist/winget/manifests/c/carterghill/winsh/$Version"
New-Item -ItemType Directory -Force -Path $folder | Out-Null
@"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.version.$schema.schema.json

$header
DefaultLocale: en-US
ManifestType: version
ManifestVersion: $schema
"@ | Set-Content "$folder/$id.yaml" -Encoding ascii

@"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.defaultLocale.$schema.schema.json

$header
PackageLocale: en-US
Publisher: carterghill
PublisherUrl: https://github.com/carterghill
PublisherSupportUrl: $homePage/issues
PackageName: winsh
PackageUrl: $homePage
License: Unspecified
ShortDescription: Native Windows shell and terminal with support for a subset of Bash syntax.
Moniker: winsh
Tags:
- command-line
- shell
- terminal
ReleaseNotesUrl: $homePage/releases/tag/v$Version
ManifestType: defaultLocale
ManifestVersion: $schema
"@ | Set-Content "$folder/$id.locale.en-US.yaml" -Encoding ascii

@"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.installer.$schema.schema.json

$header
InstallerType: inno
Scope: user
UpgradeBehavior: install
ProductCode: winsh.terminal_is1
Commands:
- winsh
- winsh-terminal
Installers:
$($installers -join "`r`n")
ManifestType: installer
ManifestVersion: $schema
"@ | Set-Content "$folder/$id.installer.yaml" -Encoding ascii

Write-Host "Validating $folder"
winget.exe validate --manifest $folder
if ($LASTEXITCODE -ne 0) { throw 'WinGet validation failed.' }
Write-Warning 'Draft only. Confirm the license and test installation and removal before submission.'
