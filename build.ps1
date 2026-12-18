# Builds the release program and a zip, using only the toolchain inside rust\.toolchain.
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$env:RUSTUP_HOME = "$root\.toolchain\rustup"
$env:CARGO_HOME  = "$root\.toolchain\cargo"
$env:PATH = "$root\.toolchain\cargo\bin;$env:PATH;$root\.toolchain\w64devkit\bin"
Push-Location $root
try {
    cargo test
    if ($LASTEXITCODE) { throw 'tests failed' }
    cargo build --release
    if ($LASTEXITCODE) { throw 'build failed' }
    New-Item -ItemType Directory -Force "$root\dist" | Out-Null
    Copy-Item "$root\target\release\rubydown.exe" "$root\dist\RubyDown.exe" -Force
    Compress-Archive -Path "$root\dist\RubyDown.exe" -DestinationPath "$root\dist\RubyDown-windows-x64.zip" -Force
    Get-FileHash "$root\dist\RubyDown.exe" -Algorithm SHA256 | Format-List
} finally { Pop-Location }
