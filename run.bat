@echo off
setlocal
cd /d "%~dp0"
chcp 65001 >nul
if not exist "settings.json" copy /y "settings.example.json" "settings.json" >nul
if not exist "target\release\x_rust_media.exe" (
    echo Run build.bat first to build the program.
    pause
    exit /b 1
)
"target\release\x_rust_media.exe" %*
set "RESULT=%ERRORLEVEL%"
echo Exit code: %RESULT%
pause
exit /b %RESULT%
