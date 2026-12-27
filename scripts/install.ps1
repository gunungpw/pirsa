[CmdletBinding()]
# Installs the Blood port of Pirsa following the layout and behavior of the
# original Rust/Rune installer (pirsa-rune branch, scripts/install.ps1):
#   %LOCALAPPDATA%\Programs\Pirsa\pirsa.exe
#   Start Menu\Programs\Pirsa.lnk
#   optional Startup\Pirsa.lnk (-Startup)
# User data in %LOCALAPPDATA%\Pirsa is never touched.
param(
    [switch]$Startup,
    [switch]$NoLaunch
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$localAppData = [Environment]::GetFolderPath('LocalApplicationData')

if ([string]::IsNullOrWhiteSpace($localAppData)) {
    throw 'Could not locate the local application data folder.'
}

# Pirsa is a per-user app. Settings, usage history, and the file index live in
# %LOCALAPPDATA%\Pirsa and are deliberately never touched by this script.
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = [Security.Principal.WindowsPrincipal]::new($identity)

if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Pirsa must be installed from a normal, non-elevated PowerShell. An elevated shell uses the administrator LOCALAPPDATA, so the app reads a different settings.toml and index and your settings appear reset. Close the elevated shell and run install.ps1 normally.'
}

Write-Host "User data preserved: $localAppData\Pirsa" -ForegroundColor DarkGray

# Single unified executable: GUI and CLI commands live in the same binary,
# installed as pirsa.exe to match the original installer layout. CLI commands
# attach to the invoking console at runtime from the GUI-subsystem PE.
$source = Join-Path $root 'pirsa.exe'
$destination = Join-Path $localAppData 'Programs\Pirsa'
$target = Join-Path $destination 'pirsa.exe'
$legacyCliTarget = Join-Path $destination 'pirsa-cli.exe'

# Blood emits console-subsystem PEs by default. The unified app is a windowed
# app, so flip the PE optional-header Subsystem field from
# IMAGE_SUBSYSTEM_WINDOWS_CUI (3) to IMAGE_SUBSYSTEM_WINDOWS_GUI (2); embedded
# CLI commands attach/allocate a console at runtime.
function Set-GuiSubsystem {
    param(
        [Parameter(Mandatory)]
        [string]$Path
    )

    $bytes = [System.IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt 0x40 -or $bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A) {
        throw "Not a PE executable: $Path"
    }

    $peOffset = [BitConverter]::ToInt32($bytes, 0x3C)
    if ($peOffset -le 0 -or $peOffset + 0x60 -gt $bytes.Length -or
        $bytes[$peOffset] -ne 0x50 -or $bytes[$peOffset + 1] -ne 0x45) {
        throw "Invalid PE header: $Path"
    }

    $optionalHeader = $peOffset + 24
    $magic = [BitConverter]::ToUInt16($bytes, $optionalHeader)
    if ($magic -ne 0x10B -and $magic -ne 0x20B) {
        throw "Unknown PE optional header magic in $Path"
    }

    $subsystemOffset = $optionalHeader + 0x44
    $subsystem = [BitConverter]::ToUInt16($bytes, $subsystemOffset)
    if ($subsystem -eq 2) {
        return
    }
    if ($subsystem -ne 3) {
        throw "Unexpected PE subsystem $subsystem in $Path"
    }

    $bytes[$subsystemOffset] = 2
    $bytes[$subsystemOffset + 1] = 0
    [System.IO.File]::WriteAllBytes($Path, $bytes)
}

function New-PirsaShortcut {
    param(
        [Parameter(Mandatory)]
        [string]$Path,
        [Parameter(Mandatory)]
        [string]$Target,
        [Parameter(Mandatory)]
        [string]$WorkingDirectory,
        [string]$IconLocation = ''
    )

    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut($Path)
    $shortcut.TargetPath = $Target
    $shortcut.WorkingDirectory = $WorkingDirectory
    $shortcut.Description = 'Pirsa (Alt+Space)'
    if ([string]::IsNullOrWhiteSpace($IconLocation)) {
        $shortcut.IconLocation = "$Target,0"
    }
    else {
        $shortcut.IconLocation = $IconLocation
    }
    $shortcut.Save()
}

# Include legacy standalone process names so an older install is stopped too.
function Get-PirsaProcess {
    @(Get-Process -Name 'pirsa', 'pirsa-gui', 'pirsa-cli' -ErrorAction SilentlyContinue)
}

function Stop-PirsaInstances {
    $running = @(Get-PirsaProcess)

    if ($running.Count -eq 0) {
        Write-Host 'No running Pirsa instance found.' -ForegroundColor DarkGray
        return
    }

    $pids = ($running | ForEach-Object { $_.Id }) -join ', '
    Write-Host "Stopping running Pirsa instance(s): $pids" -ForegroundColor Cyan

    foreach ($process in $running) {
        try {
            Stop-Process -Id $process.Id -Force -ErrorAction Stop
        }
        catch {
            Write-Warning "Could not stop PID $($process.Id): $($_.Exception.Message)"
        }
    }

    $deadline = [DateTime]::UtcNow.AddSeconds(10)
    while ([DateTime]::UtcNow -lt $deadline) {
        if (@(Get-PirsaProcess).Count -eq 0) {
            Write-Host 'Pirsa stopped.' -ForegroundColor Green
            return
        }
        Start-Sleep -Milliseconds 100
    }

    if (@(Get-PirsaProcess).Count -ne 0) {
        $pids = (@(Get-PirsaProcess) | ForEach-Object { $_.Id }) -join ', '
        throw "Pirsa is still running (PID: $pids). Close it manually and try again."
    }
}

Push-Location $root
try {
    if (-not (Get-Command blood -ErrorAction SilentlyContinue)) {
        throw 'blood was not found on PATH. Install the Blood toolchain and try again.'
    }

    # Build before touching the running app, so a failed build leaves the
    # existing installation and its process untouched.
    Write-Host 'Building Pirsa Blood (GUI + CLI)...' -ForegroundColor Cyan
    blood build -o .\pirsa.exe
    if ($LASTEXITCODE -ne 0) {
        throw "blood build failed with exit code $LASTEXITCODE"
    }
    if (-not (Test-Path -LiteralPath $source -PathType Leaf)) {
        throw "Build succeeded but $source was not produced."
    }
    Set-GuiSubsystem -Path $source

    Stop-PirsaInstances

    New-Item -ItemType Directory -Force -Path $destination | Out-Null

    for ($attempt = 1; $attempt -le 5; $attempt++) {
        try {
            Copy-Item -LiteralPath $source -Destination $target -Force -ErrorAction Stop
            break
        }
        catch {
            if ($attempt -eq 5) {
                throw "Could not replace $($target): $($_.Exception.Message)"
            }

            # A virus scanner or a process still releasing its image can hold
            # the file for a moment; retry briefly before giving up.
            Start-Sleep -Milliseconds 300
        }
    }
    if (Test-Path -LiteralPath $legacyCliTarget) {
        Remove-Item -LiteralPath $legacyCliTarget -Force -ErrorAction SilentlyContinue
    }

    # Unicode mode loads the symbol table relative to the working directory.
    $assetsSource = Join-Path $root 'assets'
    $assetsDestination = Join-Path $destination 'assets'
    New-Item -ItemType Directory -Force -Path $assetsDestination | Out-Null
    $symbolSource = Join-Path $assetsSource 'unicode-symbols.tsv'
    if (Test-Path -LiteralPath $symbolSource -PathType Leaf) {
        Copy-Item -LiteralPath $symbolSource -Destination (Join-Path $assetsDestination 'unicode-symbols.tsv') -Force
    }
    else {
        throw "Missing assets file: $symbolSource"
    }
    $iconSource = Join-Path $assetsSource 'icon.ico'
    if (Test-Path -LiteralPath $iconSource -PathType Leaf) {
        Copy-Item -LiteralPath $iconSource -Destination (Join-Path $assetsDestination 'icon.ico') -Force
    }
    else {
        throw "Missing assets file: $iconSource"
    }
    $materialSource = Join-Path $assetsSource 'material'
    if (Test-Path -LiteralPath $materialSource -PathType Container) {
        $materialDestination = Join-Path $assetsDestination 'material'
        New-Item -ItemType Directory -Force -Path $materialDestination | Out-Null
        Copy-Item -Path (Join-Path $materialSource '*') -Destination $materialDestination -Force
    }

    $programsFolder = [Environment]::GetFolderPath('Programs')
    if ([string]::IsNullOrWhiteSpace($programsFolder)) {
        throw 'Could not locate the Start Menu programs folder.'
    }

    $shortcutIcon = Join-Path $assetsDestination 'icon.ico'
    $startMenuShortcut = Join-Path $programsFolder 'Pirsa.lnk'
    New-PirsaShortcut -Path $startMenuShortcut -Target $target -WorkingDirectory $destination -IconLocation "$shortcutIcon,0"
    Write-Host "Start Menu shortcut created: $startMenuShortcut" -ForegroundColor Green

    $startupFolder = [Environment]::GetFolderPath('Startup')
    if ([string]::IsNullOrWhiteSpace($startupFolder)) {
        throw 'Could not locate the Startup folder.'
    }

    $startupShortcut = Join-Path $startupFolder 'Pirsa.lnk'

    if ($Startup) {
        New-PirsaShortcut -Path $startupShortcut -Target $target -WorkingDirectory $destination -IconLocation "$shortcutIcon,0"
        Write-Host "Startup shortcut created: $startupShortcut" -ForegroundColor Green
    }
    elseif (Test-Path -LiteralPath $startupShortcut) {
        Remove-Item -LiteralPath $startupShortcut -Force
        Write-Host "Startup shortcut removed: $startupShortcut" -ForegroundColor Green
    }

    Write-Host "Installed: $target" -ForegroundColor Green

    if ($NoLaunch) {
        Write-Host 'Pirsa is not running (-NoLaunch).' -ForegroundColor Yellow
    }
    else {
        $process = Start-Process -FilePath $target -WorkingDirectory $destination -PassThru
        Start-Sleep -Milliseconds 1200

        if ($process.HasExited) {
            throw "Pirsa started but exited immediately (exit code $($process.ExitCode))."
        }

        Write-Host 'Pirsa is running in the background. Press Alt+Space to open.' -ForegroundColor Green
    }
}
finally {
    Pop-Location
}
