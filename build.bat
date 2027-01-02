@echo off
setlocal
cd /d "%~dp0"
chcp 65001 >nul
where cargo >nul 2>nul
if errorlevel 1 (
    echo Rust/Cargo not found. Install Rust from https://rustup.rs/ and reopen this window.
    echo On Windows MSVC, install Visual Studio C++ Build Tools if the installer requests them.
    pause
    exit /b 1
)
echo [1/2] Running local Rust tests...
cargo test --locked
if errorlevel 1 (
    echo Tests or compilation failed. Copy the error text, not settings.json.
    pause
    exit /b 1
)
echo [2/2] Compiling release executable...
cargo build --release --locked
if errorlevel 1 (
    echo Build failed. Check the Rust compiler, C++ build tools, and network access to crates.io.
    pause
    exit /b 1
)
echo Ready: target\release\x_rust_media.exe
pause
