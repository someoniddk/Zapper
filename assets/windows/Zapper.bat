@echo off
rem Starts Zapper. Run install.bat once before.
setlocal
for %%I in ("%~dp0..\..") do set "ROOT=%%~fI"
set "APP=%ROOT%\target\release\zapper.exe"
rem Zapper keeps its files in HOME, which Windows does not set, and also looks
rem there for wrapper-offline-main. ZAPPER_ASSETS can name another store.
set "HOME=%USERPROFILE%"
rem The installer of eSpeak NG does not do this by itself.
set "PATH=%PATH%;%ProgramFiles%\eSpeak NG"
if not exist "%APP%" (
    echo Zapper is not built yet. Run install.bat first.
    pause
    exit /b 1
)
"%APP%"
if not "%ERRORLEVEL%"=="0" pause
