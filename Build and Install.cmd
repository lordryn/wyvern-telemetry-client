@echo off
setlocal EnableExtensions DisableDelayedExpansion
set "PSModulePath=%SystemRoot%\System32\WindowsPowerShell\v1.0\Modules"
title Wyvern Telemetry - Build and install
pushd "%~dp0" || exit /b 1
set "option="
if /i "%~1"=="-BuildOnly" set "option=-BuildOnly"
if exist ".git" goto build

rem Archive users build the pinned release in a separate, clean Git checkout.
set "version=0.2.1"
set "commit=b06621e094e02d109d9156ae34b1f83ebc2dc197890da0bbbe732f2ce44287cf"
set "gitexe=%ProgramFiles%\Git\cmd\git.exe"
if not exist "%gitexe%" set "gitexe=%LOCALAPPDATA%\Programs\Git\cmd\git.exe"
if not exist "%gitexe%" (
    echo Building from a ZIP requires Git for Windows. Install Git from https://git-scm.com/download/win
    echo or use the Windows setup from the project's Releases page.
    goto failed
)
"%SystemRoot%\System32\findstr.exe" /L /C:"\"version\": \"%version%\"" package.json >nul
if errorlevel 1 (
    echo This launcher requires the v%version% source folder.
    goto failed
)
set "dest=%LOCALAPPDATA%\WyvernBuilds\v%version%-%RANDOM%-%RANDOM%"
echo Building official v%version% from GitHub. ZIP edits are excluded.
echo Build folder: "%dest%"
mkdir "%dest%" || goto failed
cd /d "%dest%" || goto failed
set "GIT_TERMINAL_PROMPT=0"
"%gitexe%" -c credential.helper= clone --no-checkout --depth 1 --single-branch --branch v%version% https://github.com/eggmastadev/wyvern-telemetry-client.git . || goto failed
"%gitexe%" rev-parse HEAD > ".git\wyvern-revision" || goto failed
set "actual="
set /p "actual="<".git\wyvern-revision"
if not "%actual%"=="%commit%" (
    echo Unexpected source revision. Nothing was built.
    goto failed
)
"%gitexe%" checkout --detach "%commit%" || goto failed
echo Verified v%version% source.

:build
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile -NonInteractive -File ".\windows\Build-Local.ps1" %option%
if errorlevel 1 goto failed
popd
exit /b 0

:failed
popd
echo Build failed. Setup was not started. See the error above.
if not defined option pause
exit /b 1
