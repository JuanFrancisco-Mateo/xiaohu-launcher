@echo off
rem Xiaohu: builds both engines, Classic and Native, from the sources in this folder and puts them where Xiaohu-Launcher.cmd
rem looks for them. It says first what is missing for it (Rust, Microsoft's C++ build tools, the Windows SDK) and where to
rem get that; it installs none of it. Who has the release zip does not need this: both are in there.
rem Started from PowerShell 7, Windows PowerShell would look for its own commands in the wrong place.
set "PSModulePath="
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\build-from-source.ps1" %*
set "RC=%ERRORLEVEL%"
echo.
pause
exit /b %RC%
