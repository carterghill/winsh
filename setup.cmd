@echo off
powershell.exe -NoLogo -NoProfile -ExecutionPolicy RemoteSigned -File "%~dp0scripts\build.ps1" -Setup
exit /b %errorlevel%
