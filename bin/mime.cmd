@echo off
rem mime.cmd - how Claude Code starts Mime (the plugin runs this file).
rem
rem   mime.cmd               the MCP server (mime.exe serve)
rem   mime.cmd check         the setup check (any words are passed to mime.exe)
rem
rem mime.exe is not kept in the repository: it is attached to each GitHub
rem release. The first time, this file downloads the release's mime.exe into
rem %LOCALAPPDATA%\mime\bin. Before EVERY start it checks the file's SHA-256
rem fingerprint against the one written below: a changed or replaced file is
rem deleted and never run. tools\release.py writes VERSION and SHA256 here
rem for each release, from the mime.exe it built.
rem
rem Nothing may be printed on the normal output: that is where Mime talks to
rem Claude Code. Messages go to the error output (>&2).

setlocal
set "VERSION=1.0.0-dev"
set "SHA256=0000000000000000000000000000000000000000000000000000000000000000"
set "URL=https://github.com/ethereal3373/mime/releases/download/v%VERSION%/mime.exe"

set "FOLDER=%LOCALAPPDATA%\mime\bin"
set "EXE=%FOLDER%\mime-%VERSION%.exe"
set "CURL=%SystemRoot%\System32\curl.exe"
set "CERTUTIL=%SystemRoot%\System32\certutil.exe"

if exist "%EXE%" goto check
if not exist "%FOLDER%" mkdir "%FOLDER%"
echo mime: downloading mime.exe %VERSION% from GitHub... >&2
del "%EXE%.download" 2>nul
"%CURL%" --fail --silent --show-error --location --retry 2 --output "%EXE%.download" "%URL%" 1>&2
if errorlevel 1 goto download_failed
set "FILE=%EXE%.download"
call :fingerprint
if /i not "%FOUND%"=="%SHA256%" goto bad_download
move /y "%EXE%.download" "%EXE%" >nul
rem older versions are no longer needed (one still running stays until it ends)
for %%f in ("%FOLDER%\mime-*.exe") do if /i not "%%~nxf"=="mime-%VERSION%.exe" del "%%f" 2>nul

:check
set "FILE=%EXE%"
call :fingerprint
if /i not "%FOUND%"=="%SHA256%" goto changed
if "%~1"=="" goto serve
"%EXE%" %*
exit /b %ERRORLEVEL%

:serve
"%EXE%" serve
exit /b %ERRORLEVEL%

rem FOUND = the SHA-256 of FILE (certutil's 2nd line; older Windows put spaces in it)
:fingerprint
set "FOUND="
for /f "skip=1 delims=" %%h in ('""%CERTUTIL%" -hashfile "%FILE%" SHA256"') do if not defined FOUND set "FOUND=%%h"
if defined FOUND set "FOUND=%FOUND: =%"
exit /b

:download_failed
del "%EXE%.download" 2>nul
echo mime: could not download mime.exe %VERSION% from %URL% - check the internet connection, then restart Claude Code. >&2
exit /b 1

:bad_download
del "%EXE%.download" 2>nul
echo mime: the downloaded mime.exe does not match the expected fingerprint, so it was deleted and NOT started. Please report this at https://github.com/ethereal3373/mime/issues >&2
exit /b 1

:changed
del "%EXE%" 2>nul
echo mime: the downloaded mime.exe %VERSION% was changed since (its fingerprint does not match), so it was deleted and NOT started. Restart Claude Code to download it again. >&2
exit /b 1
