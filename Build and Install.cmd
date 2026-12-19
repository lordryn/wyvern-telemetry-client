@echo off
setlocal EnableExtensions DisableDelayedExpansion
set "PSModulePath=%SystemRoot%\System32\WindowsPowerShell\v1.0\Modules"
title Wyvern Telemetry - Build and install
pushd "%~dp0" || exit /b 1
set "option="
if /i "%~1"=="-BuildOnly" set "option=-BuildOnly"
if exist ".git" goto build

rem Archive users build the pinned release in a separate, clean Git checkout.
set "version=0.2.2"
set "tree=ed4349730ba9e7056b9b83a537cf5cd1e990fe23643c0ca9298248e6fbe0dc5f"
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
rem Check every tracked file except this launcher, which contains the pin.
set "GIT_INDEX_FILE=%CD%\.git\verify-index"
"%gitexe%" read-tree HEAD || goto failed
"%gitexe%" update-index --force-remove -- "Build and Install.cmd" || goto failed
"%gitexe%" write-tree > ".git\wyvern-revision" || goto failed
set "actual="
set /p "actual="<".git\wyvern-revision"
if not "%actual%"=="%tree%" (
    echo Unexpected source revision. Nothing was built.
    goto failed
)
set "GIT_INDEX_FILE="
"%gitexe%" checkout --detach HEAD || goto failed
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
