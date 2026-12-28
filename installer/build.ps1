# Compila el widget y genera target\installer\resource-monitor-<versión>-setup.exe
# Necesita Inno Setup 6: winget install JRSoftware.InnoSetup
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot

$iscc = @(
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'No se encuentra Inno Setup 6. Instálalo con: winget install JRSoftware.InnoSetup' }

Push-Location $root
try {
    cargo build --release --locked
    if ($LASTEXITCODE) { throw 'Falló la compilación' }
    $version = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages[0].version
    # Los argumentos extra pasan a ISCC, p. ej. /DName=Prueba
    & $iscc /Qp "/DVersion=$version" @args "$PSScriptRoot\setup.iss"
    if ($LASTEXITCODE) { throw 'Falló Inno Setup' }
    Get-Item "$root\target\installer\*-setup.exe" | Select-Object FullName, Length
} finally {
    Pop-Location
}
