@echo off
setlocal DisableDelayedExpansion
if not exist "%~dp0orchard.exe" (
    echo Unpack Orchard-Finder.cmd and orchard.exe into the same folder.
    pause
    exit /b 1
)
start "" "%~dp0orchard.exe" --finder shell:MyComputerFolder
