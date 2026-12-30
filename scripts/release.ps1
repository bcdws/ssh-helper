# Packages a release into dist/: the installer, the archive the app updates itself with, and the signed
# manifest that names it. Needs bin/ssh-core.exe, and Inno Setup 6 for the installer.
#   pwsh scripts/release.ps1 -Tag v0.3.0 -Key path/to/update.secret
param(
    [Parameter(Mandatory)][string]$Tag,
    [Parameter(Mandatory)][string]$Key
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Split-Path $PSScriptRoot)

$config = Get-Content nsh.json -Raw | ConvertFrom-Json
$version = $config.version
$core = [regex]::Match((Get-Content core/Cargo.toml -Raw), '(?m)^version = "(.+?)"').Groups[1].Value
if ($Tag -ne "v$version") { throw "The tag is $Tag, but nsh.json says $version." }
if ($core -ne $version) { throw "core/Cargo.toml says $core, but nsh.json says $version." }
if (-not (Test-Path bin/ssh-core.exe)) { throw 'bin/ssh-core.exe is missing.' }

$section = [regex]::Match((Get-Content CHANGELOG.md -Raw), "(?ms)^## $([regex]::Escape($version))\s*\r?\n(.*?)(?=^## |\z)")
$notes = $section.Groups[1].Value.Trim()
if (-not $notes) { throw "CHANGELOG.md has nothing about $version." }

New-Item -ItemType Directory -Force dist | Out-Null
Get-ChildItem dist -File | Remove-Item
Set-Content dist/notes.md $notes

nsh package --target windows
$archive = Get-ChildItem .nsh/out -Filter "*-$version-windows-x86_64.zip" | Select-Object -Last 1
if (-not $archive) { throw 'nsh package made no update archive.' }
Copy-Item $archive.FullName dist/
$setup = ".nsh/out/$($config.name)-setup.exe"
if (-not (Test-Path $setup) -or (Get-Item $setup).LastWriteTime -lt $archive.LastWriteTime.AddMinutes(-5)) { throw 'No installer: is Inno Setup 6 installed?' }
Copy-Item $setup "dist/$($config.name -replace ' ', '-')-$version-setup.exe"

nsh update-manifest "dist/$($archive.Name)" --notes dist/notes.md --key $Key --out dist `
    --base-url "https://github.com/$($config.updater.github)/releases/download/$Tag"
Get-ChildItem dist | Select-Object Name, Length | Out-Host
