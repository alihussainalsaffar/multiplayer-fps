@echo off
rem Double-click to play Maze Wars: opens the game on its main menu (--menu).
rem Builds the game first if it has not been built yet (needs Rust: https://rustup.rs).

rem Run from the folder this file is in, so the game finds its assets.
cd /d "%~dp0"

if not exist "target\release\client.exe" goto build
if not exist "target\release\server.exe" goto build
goto play

:build
echo Building Maze Wars for the first time, this takes a couple of minutes...
where cargo >nul 2>nul
if errorlevel 1 (
    echo.
    echo Rust is not installed. Install it from https://rustup.rs and try again.
    pause
    exit /b 1
)
cargo build --release
if errorlevel 1 (
    echo.
    echo The build failed - see the messages above.
    pause
    exit /b 1
)

:play
start "" "target\release\client.exe" --menu
