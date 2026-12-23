@echo off
rem Import RustyTree test-signing certificate so testsigning mode
rem accepts RustyTreeLX.sys / RustyTreeLXPnP.sys. Run as administrator.
net session >nul 2>&1
if errorlevel 1 (
  echo Run as administrator.
  pause
  exit /b 1
)
certutil -addstore -f Root "%~dp0RustyTreeTest.cer"
certutil -addstore -f TrustedPublisher "%~dp0RustyTreeTest.cer"
echo Certificate imported. Now run install.cmd as administrator.
pause
