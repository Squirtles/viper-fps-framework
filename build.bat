@echo off
rem Builds viper_fps.dll on Windows. Needs Rust (rustup). Double-click it.
rem The mod must sit at <viper repo>\mods\fps-framework. If this copy is somewhere else, the
rem script looks for the repo (viper-main next to this folder, or in Downloads), copies the mod
rem into it and builds there.
setlocal
cd /d "%~dp0"
where cargo >nul 2>nul || (echo Rust not found. Install from https://rustup.rs and re-run. & pause & exit /b 1)

if exist "..\..\crates\viper\Cargo.toml" goto :build
set "REPO="
for %%R in ("%~dp0..\viper-main" "%~dp0..\..\viper-main" "%USERPROFILE%\Downloads\viper-main" "%USERPROFILE%\Downloads\viper-main\viper-main") do (
  if not defined REPO if exist "%%~R\crates\viper\Cargo.toml" set "REPO=%%~fR"
)
if not defined REPO (
  echo Can't find the VIper repo. Unzip viper-main.zip, put this folder at viper-main\mods\fps-framework, run again.
  pause & exit /b 1
)
echo Mod is outside the repo; copying it to %REPO%\mods\fps-framework
xcopy /e /i /y /q "%~dp0." "%REPO%\mods\fps-framework" >nul
cd /d "%REPO%\mods\fps-framework"

:build
rustup target add x86_64-pc-windows-msvc
for %%I in ("%cd%\..\..") do set "ROOT=%%~fI"
rem Keep local paths (your user name) out of the DLL, like the repo's build.sh does.
cargo build --release --config "target.x86_64-pc-windows-msvc.rustflags=['--remap-path-prefix=%USERPROFILE%=~', '--remap-path-prefix=%ROOT%=viper']"
if errorlevel 1 (echo Build failed. & pause & exit /b 1)
if not exist dist mkdir dist
copy /y target\x86_64-pc-windows-msvc\release\viper_fps.dll dist\ >nul
copy /y viper_fps.ui.html dist\ >nul
copy /y viper_fps.toml dist\ >nul
rem Install into the game's mods folder when it is found (set GAME_MODS to override).
if not defined GAME_MODS set "GAME_MODS=C:\Grand Theft Auto VI\game\mods"
if exist "%GAME_MODS%" (
  copy /y dist\viper_fps.dll "%GAME_MODS%\" >nul && copy /y dist\viper_fps.ui.html "%GAME_MODS%\" >nul
  if not exist "%GAME_MODS%\viper_fps.toml" copy /y dist\viper_fps.toml "%GAME_MODS%\" >nul
  echo Installed into %GAME_MODS%  ^(restart the game with viper.exe^)
)
echo.
echo Built: %cd%\dist\viper_fps.dll
echo Copy dist\viper_fps.dll, viper_fps.ui.html and viper_fps.toml into the game's mods folder
echo (or the dll into the game's hotreload folder while the game runs).
pause
endlocal
