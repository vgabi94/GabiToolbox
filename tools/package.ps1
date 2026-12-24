$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    cargo build --locked --workspace --release
    if ($LASTEXITCODE) { throw 'Release build failed' }
    $out = New-Item -ItemType Directory -Force -Path 'target/portable'
    $fonts = New-Item -ItemType Directory -Force -Path (Join-Path $out 'assets/fonts')
    Copy-Item -LiteralPath 'assets/fonts/LICENSE.txt' -Destination $fonts -Force
    Copy-Item -LiteralPath 'target/release/gabi-toolbox.exe','target/release/gabi-toolbox-cli.exe','LICENSE','THIRD-PARTY-NOTICES.md','README.md' -Destination $out -Force
    Get-ChildItem -LiteralPath $out
} finally {
    Pop-Location
}

