@echo off
rem Builds CBRW in release mode from any Windows checkout.
rem   build.bat        build only
rem   build.bat run    build, then start the dorm sandbox
rem   build.bat test   build, then run the headless simulation tests
setlocal
pushd "%~dp0"

rem rustup normally installs cargo here. Keep the existing PATH intact and
rem add the conventional per-user location without referring to one account.
if exist "%USERPROFILE%\.cargo\bin" set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"

where cargo >nul 2>nul
if errorlevel 1 (
    echo cargo was not found. Install Rust from https://rustup.rs and try again.
    set "EXIT_CODE=1"
    goto :finish
)

echo Building release...
cargo build --release
if errorlevel 1 (
    echo.
    echo Build FAILED.
    set "EXIT_CODE=1"
    goto :finish
)
echo.
echo Build OK: target\release\fps_controller.exe

if /i "%~1"=="run" (
    start "CBRW" /d "%CD%" "target\release\fps_controller.exe"
    set "EXIT_CODE=0"
    goto :finish
)
if /i "%~1"=="test" (
    cargo test --release --test sim -- --nocapture --test-threads=1
    set "EXIT_CODE=%errorlevel%"
    goto :finish
)

set "EXIT_CODE=0"

:finish
popd
exit /b %EXIT_CODE%
