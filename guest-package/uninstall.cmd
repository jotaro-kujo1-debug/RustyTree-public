@echo off
rem RustyTree guest driver uninstall. Run as Administrator.
rem Stops and deletes the service, removes the driver file.
rem Junctions are separate: run junctions-undo.cmd for those.
setlocal
set DST=%SystemRoot%\System32\drivers\RustyTreeLX.sys

net session >nul 2>&1
if errorlevel 1 (
  echo REFUSED: not running as Administrator.
  echo Right-click uninstall.cmd and choose "Run as administrator".
  pause
  exit /b 1
)

echo Stopping service RustyTreeLX (ok if it was not running)...
sc stop RustyTreeLX
timeout /t 2 /nobreak >nul
echo Deleting service...
sc delete RustyTreeLX
if errorlevel 1 echo Note: service delete reported an error, maybe it never existed.

if exist "%DST%" (
  del /F "%DST%"
  if errorlevel 1 (
    echo FAILED: could not delete %DST%
    echo A reboot may be needed first if the driver was loaded.
    pause
    exit /b 1
  )
  echo Removed %DST%
) else (
  echo Driver file already gone.
)

echo.
echo Done. Verify with:  sc query RustyTreeLX
echo It should say the service does not exist.
pause
endlocal
