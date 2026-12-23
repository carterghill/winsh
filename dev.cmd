@echo off
powershell.exe -NoLogo -NoProfile -ExecutionPolicy RemoteSigned -File "%~dp0scripts\build.ps1" -Watch
exit /b %errorlevel%
