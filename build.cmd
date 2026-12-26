@echo off
setlocal
cd /d "%~dp0"
rem Build outside the project: this folder may be synced by OneDrive, and build files run to gigabytes.
if not defined CARGO_TARGET_DIR set "CARGO_TARGET_DIR=%LOCALAPPDATA%\Temp\digital-wellbeing-build"
rem Include Microsoft's C runtime, which not every PC has, and leave the name of whoever builds it out of the program.
set "FLAGS='-Ctarget-feature=+crt-static', '--remap-path-prefix=%USERPROFILE%=~'"
cargo build --release --config "build.rustflags=[%FLAGS%]" || exit /b 1
if not exist dist mkdir dist
copy /y "%CARGO_TARGET_DIR%\release\DigitalWellbeing.exe" dist\ >nul || (
  echo Could not replace dist\DigitalWellbeing.exe. Quit Digital Wellbeing from its tray icon and try again.
  exit /b 1
)
echo Built dist\DigitalWellbeing.exe
