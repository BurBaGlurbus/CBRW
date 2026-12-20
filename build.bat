@echo off
rem Builds the Crab Game controller in release mode.
rem   build.bat        build only
rem   build.bat run    build, then start the test level
rem   build.bat test   build, then run the headless sim tests
setlocal
cd /d "%~dp0"

rem Rust is installed here but is not on PATH.
set "PATH=%USERPROFILE%\.cargo\bin;C:\Users\ANIMA\.cargo\bin;%PATH%"

where cargo >nul 2>nul
if errorlevel 1 (
    echo cargo was not found. Install Rust from https://rustup.rs and try again.
    pause
    exit /b 1
)

echo Building release...
cargo build --release
if errorlevel 1 (
    echo.
    echo Build FAILED.
    pause
    exit /b 1
)
echo.
echo Build OK: target\release\fps_controller.exe

if /i "%~1"=="run" (
    start "" "target\release\fps_controller.exe"
    exit /b 0
)
if /i "%~1"=="test" (
    cargo test --release --test sim -- --nocapture --test-threads=1
    pause
    exit /b %errorlevel%
)

pause
