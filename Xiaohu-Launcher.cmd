@echo off
rem Xiaohu Launcher (scripts\launcher-gui.ps1): modes, this PC's readiness, the settings
rem file, the report and the guides in one window. ASCII only. PLAY_FRAMEGEN.cmd, PLAY_16GB.cmd and REPORT.cmd
rem still work as before; the window starts them.
rem   Xiaohu-Launcher.cmd            the window
rem   Xiaohu-Launcher.cmd selftest   builds the window and checks it without showing it or starting the game
setlocal
set "PS1=%~dp0scripts\launcher-gui.ps1"
set "GUI=%PS1%"
set "PSH=powershell"
where pwsh >nul 2>nul && set "PSH=pwsh"
if not exist "%PS1%" (
  echo Not found: "%PS1%"
  echo.
  echo If you started this from inside the zip: close this window and extract the WHOLE zip first.
  echo Right-click the zip, choose Extract All, then start Xiaohu-Launcher.cmd from the extracted folder.
  if not defined XIAOHU_NO_PAUSE pause
  exit /b 1
)
if /i "%~1"=="selftest" goto :selftest
rem It shows a small window at once and then runs launcher-gui.ps1. Without it that one is started itself.
if exist "%~dp0scripts\launcher-start.ps1" set "PS1=%~dp0scripts\launcher-start.ps1"
rem An update starts this file in the hidden window of its helper (.xiaohu-update\...\apply-update.cmd). Nobody would read a word of it there, and
rem "pause" would wait for ever: so it goes on in a window of its own. (By a name without its folder: cmd would read the folder's name once more.)
set "ANEW="
setlocal enabledelayedexpansion
set "HOW=!cmdcmdline!"
if not "!HOW:\.xiaohu-update\=!"=="!HOW!" (endlocal & set "ANEW=1") else endlocal
if defined ANEW if not "%~d0"=="\\" (
  start "Xiaohu Launcher" /D "%~dp0." "%ComSpec%" /d /c .\Xiaohu-Launcher.cmd
  exit /b 0
)
rem launcher-start.ps1 takes this file away right before it begins the launcher. Is it still there afterwards, the launcher was never reached: a virus
rem scanner or a rule of this PC stopped that script, or this PC's PowerShell 7 is broken. Then the launcher is started without it, by Windows' own.
set "XH_START_MARK="
if not "%PS1%"=="%GUI%" set "XH_START_MARK=%TEMP%\xiaohu-start-%RANDOM%%RANDOM%.txt"
if defined XH_START_MARK (echo The launcher takes this away when it starts.)>"%XH_START_MARK%" 2>nul
rem (The game has a black window too, and closing that one ends the game: so this one says whose it is.)
title Xiaohu Launcher
rem One parenthesized block ending in exit /b: cmd parses it into memory before running PowerShell, so replacing
rem Xiaohu-Launcher.cmd on disk during an in-app update never makes this running cmd read the new file mid-stream.
(
  echo Starting Xiaohu Launcher...
  echo Keep this window open ^(or minimize it^) while the launcher is running.
  %PSH% -NoProfile -ExecutionPolicy Bypass -STA -File "%PS1%" && exit /b 0
  if defined XH_START_MARK if exist "%XH_START_MARK%" (
    del "%XH_START_MARK%" >nul 2>nul
    "%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -STA -File "%GUI%" && exit /b 0
  )
  echo.
  echo Xiaohu Launcher exited with an error.
  echo If it failed to open:
  echo   - Downloaded zip: right-click the zip, Properties, tick Unblock, click OK, then Extract All again.
  echo   - PC script rule ^(ExecutionPolicy^): check the message above ^(on a work or school PC, ask its admin^).
  echo   - Smart App Control ^(Windows 11^): it can block unsigned launchers and games with a Windows Security popup
  echo     or silent exit; check Windows Security, App and browser control, Smart App Control settings.
  if not defined XIAOHU_NO_PAUSE pause
  exit /b 1
)

:selftest
%PSH% -NoProfile -ExecutionPolicy Bypass -STA -File "%PS1%" -SelfTest
set "RC=%errorlevel%"
if not defined XIAOHU_NO_PAUSE pause
exit /b %RC%
