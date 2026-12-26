@echo off
rem Deletes all earlier build output, then builds the release version from scratch.
rem Downloaded crates are kept, so nothing is downloaded again.
setlocal
cd /d "%~dp0"

tasklist /FI "IMAGENAME eq deep-storage.exe" | "%SystemRoot%\System32\find.exe" /I "deep-storage.exe" >nul
if not errorlevel 1 (
    echo Deep Storage is running. Choose Quit in its tray menu, then try again.
    exit /b 1
)

cargo clean || exit /b 1
cargo build --release || exit /b 1

echo.
echo Done: %~dp0target\release\deep-storage.exe
