@echo off
setlocal
set "PSModulePath=%SystemRoot%\System32\WindowsPowerShell\v1.0\Modules"
title Wyvern Telemetry - Build and install
pushd "%~dp0" || exit /b 1
set "option="
if /i "%~1"=="-BuildOnly" set "option=-BuildOnly"
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile -NonInteractive -File ".\windows\Build-Local.ps1" %option%
set "result=%errorlevel%"
popd
if not "%result%"=="0" (
    echo Build failed. Setup was not started. See the error above.
    if not defined option pause
)
exit /b %result%
