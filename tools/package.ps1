$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    cargo build --locked --workspace --release
    if ($LASTEXITCODE) { throw 'Release build failed' }
    $out = New-Item -ItemType Directory -Force -Path 'target/portable'
    $fonts = New-Item -ItemType Directory -Force -Path (Join-Path $out 'assets/fonts')
    Copy-Item -LiteralPath 'assets/fonts/LICENSE.txt' -Destination $fonts -Force
    Copy-Item -LiteralPath 'target/release/gabi-toolbox.exe','target/release/gabi-toolbox-cli.exe','LICENSE','THIRD-PARTY-NOTICES.md','README.md' -Destination $out -Force
    # The release asset. The launcher looks for this exact name and folder when it updates itself.
    $version = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages.Where({ $_.name -eq 'gabi-toolbox-gui' })[0].version
    $stage = 'target/release-package/gabi-toolbox'
    if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
    New-Item -ItemType Directory -Force -Path $stage | Out-Null
    # Named files only: target/portable may hold the settings and apps of a test run.
    foreach ($item in 'gabi-toolbox.exe','gabi-toolbox-cli.exe','LICENSE','THIRD-PARTY-NOTICES.md','README.md','assets') {
        Copy-Item -Recurse -LiteralPath (Join-Path $out $item) -Destination $stage
    }
    $zip = "target/gabi-toolbox-v$version-windows-x86_64.zip"
    Compress-Archive -Path $stage -DestinationPath $zip -Force
    Get-ChildItem -LiteralPath $out
    Get-Item -LiteralPath $zip
} finally {
    Pop-Location
}

