@echo off
title "RubyDown - Build and Package Installer"
echo ==============================================
echo 1/2 Compiling Python application with PyInstaller...
echo ==============================================
pyinstaller RubyDown.spec --noconfirm
if %errorlevel% neq 0 (
    echo PyInstaller build failed!
    pause
    exit /b %errorlevel%
)

echo ==============================================
echo 2/2 Compiling Setup Installer with Inno Setup...
echo ==============================================
"C:\Users\sagiv\AppData\Local\Programs\Inno Setup 7\ISCC.exe" installer.iss
if %errorlevel% neq 0 (
    echo Inno Setup compilation failed!
    pause
    exit /b %errorlevel%
)

echo ==============================================
echo SUCCESS! Setup created at Output\RubyDown-Setup.exe
echo ==============================================
pause
