@echo off
rem Xiaohu: downloads the Intel XeSS SDK runtime libraries (libxess.dll for XeSS-SR upscaling,
rem libxess_fg.dll for XeSS frame generation, and libxell.dll for XeLL low latency) from Intel's
rem official GitHub release and puts them in xess\
rem in this folder. Run it once. They are Intel's files under the Intel Simplified Software License,
rem which is saved beside them; this repository does not contain them.
rem Started from PowerShell 7, Windows PowerShell would look for its own commands (Get-FileHash) in the wrong place.
set "PSModulePath="
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\get-intel-xess.ps1" %*
set "RC=%errorlevel%"
rem Where the launcher waits for the files this window closes by itself, as Get-AMD-FSR.cmd does. (What went wrong is kept, and the launcher says it.)
if defined XIAOHU_FETCH_NO_PAUSE exit /b %RC%
echo.
pause
