@echo off
cd /d "%~dp0"
setlocal
set "widget=%~dp0dist\rust\ZentaoWidget\ZentaoWidget.exe"
if not exist "%widget%" (
  echo Rust package missing. Run npm ci and npm run pack first.
  exit /b 1
)
start "" /d "%~dp0dist\rust\ZentaoWidget" "%widget%" %*
