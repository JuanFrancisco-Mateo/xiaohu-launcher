@echo off
rem Xiaohu: fetches FFmpeg 9.1 (about 105 MB, once) from its publisher into camera-suite\ReplayEditor\ffmpeg in this
rem folder. Only the camera suite needs it, to record and to save video. The launcher runs this when you switch the
rem camera suite on (page Mods). FFmpeg is its authors' work under the GNU GPL version 3; its licence is saved beside it.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\get-ffmpeg.ps1" %*
set "RC=%ERRORLEVEL%"
echo.
if not "%RC%"=="0" pause
exit /b %RC%
