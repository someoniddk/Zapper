@echo off
rem Installs what Zapper needs, builds it and adds it to the Start menu for this
rem user. What is already there is left alone, so it can be run again.
rem Undo: delete the shortcut it names. The tools are listed in Settings, Apps.
setlocal
for %%I in ("%~dp0..\..") do set "ROOT=%%~fI"
set "LAUNCHER=%~dp0Zapper.bat"
set "ICON=%~dp0zapper.ico"
set "SHORTCUT=%APPDATA%\Microsoft\Windows\Start Menu\Programs\Zapper.lnk"
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
rem Programs installed further down are not on this window's PATH by themselves.
set "PATH=%PATH%;%USERPROFILE%\.cargo\bin;%ProgramFiles%\Git\cmd;%ProgramFiles%\eSpeak NG;%LOCALAPPDATA%\Microsoft\WinGet\Links"

echo This installs what is missing of Rust, the Visual Studio Build Tools, FFmpeg
echo and eSpeak NG, then builds Zapper and adds it to the Start menu.
echo The Build Tools are a download of several GB.
echo.
choice /c YN /m "Continue"
if errorlevel 2 exit /b 0

where winget >nul 2>nul
if errorlevel 1 (
    echo This needs winget. Install "App Installer" from the Microsoft Store.
    goto failed
)
call :need cargo Rustlang.Rustup Rust
if errorlevel 1 goto failed
call :need ffmpeg Gyan.FFmpeg FFmpeg
if errorlevel 1 goto failed
call :need espeak-ng eSpeak-NG.eSpeak-NG "eSpeak NG"
if errorlevel 1 goto failed

call :have_msvc
if not errorlevel 1 goto artwork
echo.
echo Installing the Visual Studio Build Tools...
winget install -e --id Microsoft.VisualStudio.2022.BuildTools --source winget --override "--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
call :have_msvc
if not errorlevel 1 goto artwork
echo The C++ tools are missing. Open the Visual Studio Installer and add
echo "Desktop development with C++", then run this again.
goto failed

:artwork
if defined ZAPPER_ASSETS goto build
if exist "%USERPROFILE%\wrapper-offline-main\resources\static\store" goto build
echo.
echo The classic artwork and fonts are not part of Zapper. They come from Wrapper:
echo Offline, which would go to %USERPROFILE%\wrapper-offline-main
choice /c YN /m "Download it now"
if errorlevel 2 goto build
call :need git Git.Git Git
if errorlevel 1 goto failed
git clone --depth 1 https://github.com/wrapper-offline/wrapper-offline "%USERPROFILE%\wrapper-offline-main"
if errorlevel 1 goto failed

:build
echo.
echo Building Zapper. The first time takes a few minutes...
cd /d "%ROOT%"
if errorlevel 1 goto failed
cargo build --release
if errorlevel 1 goto failed

rem The names come from the variables above, so no character in them can do harm.
powershell -NoProfile -Command "$s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:SHORTCUT); $s.TargetPath = $env:LAUNCHER; $s.WorkingDirectory = $env:ROOT; $s.IconLocation = $env:ICON; $s.WindowStyle = 7; $s.Save()"
if errorlevel 1 goto failed
echo.
echo Installed %SHORTCUT%
echo Zapper is in the Start menu now.
pause
exit /b 0

:failed
echo.
echo Zapper was not installed.
pause
exit /b 1

rem Install a program unless it is there: its command, winget's name for it, and
rem what people call it.
:need
where %1 >nul 2>nul
if not errorlevel 1 exit /b 0
winget list -e --id %2 --source winget --disable-interactivity >nul 2>nul
if "%ERRORLEVEL%"=="0" exit /b 0
echo.
echo Installing %~3...
winget install -e --id %2 --source winget
rem winget's errors are negative, which "if errorlevel" would take for success.
if not "%ERRORLEVEL%"=="0" exit /b 1
exit /b 0

rem Whether the C++ tools Rust links with are installed.
:have_msvc
if not exist "%VSWHERE%" exit /b 1
"%VSWHERE%" -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath | findstr /r "." >nul
exit /b %ERRORLEVEL%
