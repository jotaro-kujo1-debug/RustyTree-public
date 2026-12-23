@echo off
rem RustyTree one-root profile junctions, reverse -- run INSIDE the guest,
rem as your normal user.
rem
rem Plain version: removes the junction signs only, then renames your
rem saved *.pre-junction-<date> folder back to its real name if one is
rem sitting there. The files on the Linux side are NOT touched: removing
rem a junction removes the sign, never the folder it points at.
rem That is why this script uses plain rmdir on the junction and never
rem a recursive delete anywhere near a profile path.

setlocal

call :unlink Documents
call :unlink Desktop
call :unlink Pictures
call :unlink Music
call :unlink Videos
call :unlink Downloads
call :unlink "Saved Games"

echo.
echo Done. Linux-side profile files were not touched.
endlocal
exit /b 0

:unlink
set "NAME=%~1"
set "LOCAL=%USERPROFILE%\%NAME%"

rem Only remove it if it really is a junction/reparse point.
fsutil reparsepoint query "%LOCAL%" >nul 2>&1
if errorlevel 1 (
  echo %NAME%: not a junction, left alone.
  goto :eof
)

rem rmdir on a junction removes the sign only. No recursive flag, ever.
rmdir "%LOCAL%"
if errorlevel 1 (
  echo %NAME%: FAILED to remove junction.
  goto :eof
)
echo %NAME%: junction removed.

rem Put the saved real folder back, if there is one.
set "RESTORED="
for /d %%D in ("%USERPROFILE%\%NAME%.pre-junction-*") do (
  if not defined RESTORED (
    ren "%%D" "%NAME%"
    if not errorlevel 1 (
      echo %NAME%: restored %%~nxD back to %NAME%
      set "RESTORED=1"
    )
  )
)
if not defined RESTORED echo %NAME%: no pre-junction backup to restore.
goto :eof
