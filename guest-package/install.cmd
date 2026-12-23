@echo off
rem RustyTree guest driver install. Run as Administrator.
rem Legacy (non-PnP) service driver: no INF, installed as a kernel
rem service. Nothing here is silent; every step reports.
setlocal
set SYS=%~dp0RustyTreeLX.sys
set DST=%SystemRoot%\System32\drivers\RustyTreeLX.sys

net session >nul 2>&1
if errorlevel 1 (
  echo REFUSED: not running as Administrator.
  echo Right-click install.cmd and choose "Run as administrator".
  pause
  exit /b 1
)
if not exist "%SYS%" (
  echo REFUSED: RustyTreeLX.sys not found next to install.cmd.
  echo Extract the whole zip first, then run install.cmd from the folder.
  pause
  exit /b 1
)

echo Copying driver to %DST%
copy /Y "%SYS%" "%DST%"
if errorlevel 1 (
  echo FAILED: copy did not work. Nothing installed.
  pause
  exit /b 1
)

sc query RustyTreeLX >nul 2>&1
if not errorlevel 1 (
  echo Service RustyTreeLX already exists, stopping it first...
  sc stop RustyTreeLX
  sc delete RustyTreeLX
  timeout /t 2 /nobreak >nul
)

echo Creating kernel service RustyTreeLX (demand start)...
sc create RustyTreeLX type= kernel start= demand binPath= "%DST%" DisplayName= "RustyTree LXCore wrapper"
if errorlevel 1 (
  echo FAILED: sc create did not work. Driver file is copied but no service.
  pause
  exit /b 1
)

echo Starting driver...
sc start RustyTreeLX
if errorlevel 1 (
  echo.
  echo START FAILED. Most common cause: the driver is unsigned and
  echo Windows refused to load it. See README.txt, test-signing section:
  echo   bcdedit /set testsigning on
  echo then reboot, then run install.cmd again.
  echo Service exists but is not running. Nothing else changed.
  pause
  exit /b 1
)

echo.
echo Driver started. Current state:
sc query RustyTreeLX
echo.
echo STATE should say RUNNING. That means the wrapper driver loaded.
echo If the VM has no ivshmem ring device, the driver still loads and
echo simply reports no ring; it does not fake answers. See README.txt.
pause
endlocal
