$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$root = (Get-Location).Path
$env:CARGO_HOME = Join-Path $root 'tmp/cargo-home'
$env:CARGO_TARGET_DIR = Join-Path $root 'tmp/build'
$env:TMP = Join-Path $root 'tmp/scratch'
$env:TEMP = $env:TMP
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
New-Item -ItemType Directory -Force $env:CARGO_HOME,$env:CARGO_TARGET_DIR,$env:TMP,'release/windows' | Out-Null
cargo build --locked --release --target x86_64-pc-windows-msvc --features gui --bin collector
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Copy-Item (Join-Path $env:CARGO_TARGET_DIR 'x86_64-pc-windows-msvc/release/collector.exe') 'release/windows/collector.exe' -Force
