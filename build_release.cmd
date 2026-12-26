@echo off
setlocal
cd /d "%~dp0"

cargo build --release --offline
if errorlevel 1 exit /b %errorlevel%

copy /Y "target\release\WinReinstallKit.exe" "..\WinReinstallKit.exe" >nul
if errorlevel 1 (
    echo [WRK] Failed to sync release EXE to parent directory.
    exit /b 1
)

for %%I in ("%~dp0..\WinReinstallKit.exe") do echo [WRK] Release EXE synced to: %%~fI
endlocal
