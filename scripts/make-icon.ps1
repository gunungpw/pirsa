# Regenerates the Windows icon assets from the source SVG.
# Requires ImageMagick 7 (`magick`) with SVG support.

[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$assets = Join-Path $root 'assets'
$sourcePath = Join-Path $assets 'pirsa-icon.svg'

if (-not (Get-Command magick -ErrorAction SilentlyContinue)) {
    throw 'ImageMagick (magick) is required to regenerate the icon.'
}

& magick -background none $sourcePath -resize 1024x1024 (Join-Path $assets 'icon.png')
if ($LASTEXITCODE -ne 0) { throw 'PNG generation failed.' }

& magick (Join-Path $assets 'icon.png') -define icon:auto-resize=256,128,64,48,32,24,16 (Join-Path $assets 'icon.ico')
if ($LASTEXITCODE -ne 0) { throw 'ICO generation failed.' }

Write-Host 'Regenerated assets/icon.png and icon.ico.' -ForegroundColor Green
