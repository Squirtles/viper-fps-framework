@echo off
rem Publishes this mod to GitHub: creates the repo (public) the first time, commits and pushes the
rem source, and makes a release with the built DLL attached (tag v<version from Cargo.toml>).
rem Run build.bat first. Re-run any time: it pushes new changes and updates the release files.
rem Usage: publish.bat [repo-name]   (default: viper-fps-framework)
setlocal EnableDelayedExpansion
cd /d "%~dp0"

set "REPO_NAME=viper-fps-framework"
if not "%~1"=="" set "REPO_NAME=%~1"

where git >nul 2>nul || (echo Git is not installed. Run:  winget install Git.Git   then open a new window and re-run. & pause & exit /b 1)
where gh  >nul 2>nul || (echo GitHub CLI is not installed. Run:  winget install GitHub.cli   then open a new window and re-run. & pause & exit /b 1)

if not exist "dist\viper_fps.dll" (echo dist\viper_fps.dll not found: run build.bat first. & pause & exit /b 1)

rem Sign in once (opens the browser).
gh auth status >nul 2>nul
if errorlevel 1 (
  echo Signing in to GitHub...
  gh auth login -h github.com -p https -w -s repo || (echo Sign-in failed. & pause & exit /b 1)
)
for /f "usebackq delims=" %%U in (`gh api user --jq .login`) do set "GH_USER=%%U"
if not defined GH_USER (echo Could not read your GitHub user name. & pause & exit /b 1)

rem Version from Cargo.toml (version = "x.y.z").
set "VER="
for /f "tokens=2 delims==" %%V in ('findstr /b /c:"version" Cargo.toml') do if not defined VER set "VER=%%V"
set "VER=!VER: =!"
set "VER=!VER:"=!"
if not defined VER set "VER=1.0.0"
set "TAG=v!VER!"

echo.
echo Publishing as !GH_USER!/!REPO_NAME!  version !VER!
echo The repository is PUBLIC (VIper's GPL-3.0 licence expects the source to be shared with the DLL).
echo Press Ctrl+C to stop, or
pause

rem Local repo.
if not exist ".git" (
  git init -q
  git checkout -q -b main 2>nul
)
for /f "usebackq delims=" %%N in (`git config user.name`) do set "GNAME=%%N"
if not defined GNAME git config user.name "!GH_USER!"
for /f "usebackq delims=" %%E in (`git config user.email`) do set "GMAIL=%%E"
if not defined GMAIL git config user.email "!GH_USER!@users.noreply.github.com"

git add -A
git diff --cached --quiet
if errorlevel 1 git commit -q -m "viper_fps !VER!"
git rev-parse --verify -q HEAD >nul || (echo Nothing to commit. & pause & exit /b 1)
git branch -M main

rem Remote repo: create it if it doesn't exist yet.
gh repo view "!GH_USER!/!REPO_NAME!" >nul 2>nul
if errorlevel 1 (
  gh repo create "!REPO_NAME!" --public --description "VIper FPS Framework: frame-time overlay, adaptive quality governor, stutter control and insights for GTA VI on VIper" || (echo Could not create the repo. & pause & exit /b 1)
)
git remote get-url origin >nul 2>nul
if errorlevel 1 (
  git remote add origin "https://github.com/!GH_USER!/!REPO_NAME!.git"
) else (
  git remote set-url origin "https://github.com/!GH_USER!/!REPO_NAME!.git"
)
gh auth setup-git >nul 2>nul
git push -u origin main || (echo Push failed. & pause & exit /b 1)

rem Release with the built files.
set "FILES=dist\viper_fps.dll dist\viper_fps.ui.html dist\viper_fps.toml"
gh release view "!TAG!" -R "!GH_USER!/!REPO_NAME!" >nul 2>nul
if errorlevel 1 (
  gh release create "!TAG!" !FILES! -R "!GH_USER!/!REPO_NAME!" --title "VIper FPS Framework !VER!" --notes "Drop viper_fps.dll, viper_fps.ui.html and viper_fps.toml into the game's mods folder, start with viper.exe. Ctrl+Insert opens the menu. Build from source: put this repo at <viper repo>\mods\fps-framework and run build.bat." || (echo Release failed. & pause & exit /b 1)
) else (
  gh release upload "!TAG!" !FILES! -R "!GH_USER!/!REPO_NAME!" --clobber || (echo Release upload failed. & pause & exit /b 1)
)

echo.
echo Done.
echo   Source:  https://github.com/!GH_USER!/!REPO_NAME!
echo   Release: https://github.com/!GH_USER!/!REPO_NAME!/releases/tag/!TAG!
echo Put the Source link in the launcher's "Source Repo URL" field.
pause
endlocal
