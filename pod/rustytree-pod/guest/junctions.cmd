@echo off
rem RustyTree one-root profile junctions -- run INSIDE the guest, as your
rem normal user (no admin needed for junctions).
rem
rem Plain version: your Documents/Desktop/etc. inside Windows become
rem signs pointing at the ONE real profile on the Linux side, shared by
rem the pod as \\10.0.2.4\qemu. No sync, one copy. Linux apps and guest
rem apps read the same files because there is only one set of files.
rem
rem Safety: nothing is ever deleted. A real folder that is in the way is
rem RENAMED to <name>.pre-junction-<date> and left sitting next to the
rem junction for you to merge by hand. Safe to run again: folders that
rem are already junctions are skipped.
rem
rem NOT junctioned, on purpose: NTUSER.DAT and the registry hives stay
rem guest-local (Windows locks them live). Registry goes through the
rem doorbell seat later, not through a folder sign.

setlocal
set SHARE=\\10.0.2.4\qemu

if not exist "%SHARE%\" (
  echo REFUSED: %SHARE% not reachable. Is the pod up with the profile
  echo share on ^(RT_POD_PROFILE_SMB=1 in compose.yaml^)? Nothing changed.
  exit /b 1
)

for /f %%i in ('powershell -NoProfile -Command "Get-Date -Format yyyyMMdd-HHmmss"') do set STAMP=%%i
if not defined STAMP set STAMP=undated

call :link Documents
call :link Desktop
call :link Pictures
call :link Music
call :link Videos
call :link Downloads
call :link "Saved Games"

echo.
echo Done. Old real folders, if any, are renamed *.pre-junction-%STAMP%
echo next to the junctions. Nothing was deleted.
endlocal
exit /b 0

:link
set "NAME=%~1"
set "LOCAL=%USERPROFILE%\%NAME%"
set "TARGET=%SHARE%\%NAME%"

rem Already a junction/reparse point? Skip. Idempotent.
fsutil reparsepoint query "%LOCAL%" >nul 2>&1
if not errorlevel 1 (
  echo %NAME%: already a junction, skipped.
  goto :eof
)

rem Make sure the real folder exists on the Linux side first.
if not exist "%TARGET%\" mkdir "%TARGET%"

rem Real folder in the way: rename it, never delete it.
if exist "%LOCAL%\" (
  ren "%LOCAL%" "%NAME%.pre-junction-%STAMP%"
  if errorlevel 1 (
    echo %NAME%: REFUSED, could not rename existing folder. Left as-is.
    goto :eof
  )
  echo %NAME%: existing folder renamed to %NAME%.pre-junction-%STAMP%
)

mklink /J "%LOCAL%" "%TARGET%"
if errorlevel 1 (
  echo %NAME%: FAILED to create junction.
) else (
  echo %NAME%: junction -^> %TARGET%
)
goto :eof
