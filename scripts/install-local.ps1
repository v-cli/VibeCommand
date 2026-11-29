param(
    [switch]$StopRunningProcesses
)

$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
$ownedPaths = @(
    (Join-Path $cargoBin 'vc.exe'),
    (Join-Path $cargoBin 'vibecommand.exe'),
    (Join-Path $cargoBin 'va.exe'),
    (Join-Path $cargoBin 'vibeagent.exe'),
    (Join-Path $cargoBin 'vcli.exe'),
    (Join-Path $cargoBin 'vibecli.exe'),
    (Join-Path $cargoBin 'v-cli.exe')
) | ForEach-Object { [System.IO.Path]::GetFullPath($_).ToLowerInvariant() }

$running = @(Get-CimInstance Win32_Process | Where-Object {
    if (-not $_.ExecutablePath) {
        return $false
    }
    $path = [System.IO.Path]::GetFullPath($_.ExecutablePath).ToLowerInvariant()
    $ownedPaths -contains $path
})

if ($running.Count -gt 0) {
    Write-Host 'Detected running installed VibeCommand processes:' -ForegroundColor Yellow
    $running | Select-Object ProcessId, Name, ExecutablePath, CommandLine | Format-Table -AutoSize

    if (-not $StopRunningProcesses) {
        Write-Host ''
        Write-Host 'cargo install cannot overwrite a running Windows executable.' -ForegroundColor Yellow
        Write-Host 'Close the processes above, or rerun this script with -StopRunningProcesses.' -ForegroundColor Yellow
        exit 1
    }

    $running | ForEach-Object {
        Stop-Process -Id $_.ProcessId -Force
    }

    Start-Sleep -Milliseconds 500

    $remaining = @(Get-CimInstance Win32_Process | Where-Object {
        if (-not $_.ExecutablePath) {
            return $false
        }
        $path = [System.IO.Path]::GetFullPath($_.ExecutablePath).ToLowerInvariant()
        $ownedPaths -contains $path
    })

    if ($remaining.Count -gt 0) {
        Write-Error 'Some installed VibeCommand processes are still running after Stop-Process.'
    }
}

Push-Location $repoRoot
try {
    $cargoOptions = @()
    if (Test-Path '../.cargo/local-cores.toml') {
        $cargoOptions = @('--config', '../.cargo/local-cores.toml')
    }
    & cargo @cargoOptions install --path . --force
    exit $LASTEXITCODE
}
finally {
    Pop-Location
}
