[CmdletBinding()]
param([string]$Binary)
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '../..')
try {
    if (-not $Binary) {
        cargo build --locked --release -p neardesk-app --features hwcodec
        if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed' }
        $Binary = 'target/release/neardesk.exe'
    }
    $Stage = Join-Path 'target/dist' ([guid]::NewGuid().ToString())
    New-Item -ItemType Directory -Path $Stage -Force | Out-Null
    try {
        Copy-Item -LiteralPath $Binary -Destination (Join-Path $Stage 'neardesk.exe')
        Copy-Item -LiteralPath 'docs/USER-GUIDE.md' -Destination $Stage
        Copy-Item -LiteralPath 'README.md' -Destination $Stage
        Compress-Archive -Path (Join-Path $Stage '*') -DestinationPath 'target/dist/NearDesk-windows.zip' -Force
    } finally {
        Remove-Item -LiteralPath $Stage -Recurse -Force
    }
} finally {
    Pop-Location
}
