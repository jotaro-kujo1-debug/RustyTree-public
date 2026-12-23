@echo off
rem RustyTreeLXPnP install - run as administrator, test-signing on.
rem Unsigned driver: bcdedit /set testsigning on, reboot first.
rem Legacy RustyTreeLX service must be uninstalled first or the
rem \\.\RustyTreeLX name collides. This script checks and stops.
net session >nul 2>&1
if errorlevel 1 (
  echo ERROR: run as administrator. Nothing changed.
  exit /b 1
)
sc query RustyTreeLX >nul 2>&1
if not errorlevel 1 (
  echo ERROR: legacy RustyTreeLX service exists. Uninstall it first
  echo with guest-package uninstall.cmd, then run this again.
  exit /b 1
)
if not exist "%~dp0RustyTreeLXPnP.sys" (
  echo ERROR: RustyTreeLXPnP.sys missing beside this script.
  echo Build it first: bash build.sh  ^(host side^)
  exit /b 1
)
pnputil /add-driver "%~dp0RustyTreeLX.inf" /install
echo pnputil exit code: %ERRORLEVEL%
sc query RustyTreeLXPnP
echo.
echo Check Device Manager: System devices, RustyTreeLX ivshmem.
echo No device listed = pod ivshmem device absent, driver idle.
