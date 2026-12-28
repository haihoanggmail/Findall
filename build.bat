@echo off
setlocal
cd /d "%~dp0"
set "PATH=%PATH%;%USERPROFILE%\.cargo\bin"
set "OUT=src-tauri\target\release\bundle\nsis"
if not exist "logo.ico" goto nologo
if not exist "ocr\tesseract.exe" goto noocr
where node >nul 2>nul || goto nonode
where cargo >nul 2>nul || goto norust
set "VSW=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
if not exist "%VSW%" goto nomsvc
"%VSW%" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath | findstr "." >nul || goto nomsvc

echo [1/3] Cai thu vien giao dien...
call npm ci || goto fail
echo [2/3] Kiem thu phan loi...
cargo test --locked --manifest-path core\Cargo.toml || goto fail
echo [3/3] Build bo cai, lan dau co the rat lau...
if exist "%OUT%" rmdir /s /q "%OUT%"
call npm run tauri build || goto fail
if not exist "%OUT%\*.exe" goto fail

echo.
echo XONG. Bo cai nam trong %OUT%
start "" "%~dp0%OUT%"
pause
exit /b 0

:nologo
echo Thieu file logo.ico trong thu muc du an.
goto end
:noocr
echo Thieu thu muc ocr. Giai nen lai day du file zip.
goto end
:nonode
echo Chua co Node.js. Cai ban 22 LTS tai https://nodejs.org roi chay lai.
goto end
:norust
echo Chua co Rust. Cai tai https://rustup.rs roi mo lai file nay.
goto end
:nomsvc
echo Chua co Visual C++ Build Tools. Cai "Desktop development with C++" tai
echo https://visualstudio.microsoft.com/visual-cpp-build-tools/
goto end
:fail
echo.
echo BUILD LOI. Copy cac dong loi phia tren de gui di.
:end
pause
exit /b 1
