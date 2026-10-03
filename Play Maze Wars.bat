@echo off
rem Double-click to play Maze Wars: updates the build and opens the main menu.
rem Needs Rust: https://rustup.rs

rem Run from the folder this file is in, so the game finds its assets.
cd /d "%~dp0"

echo Building Maze Wars (incremental builds should be quick)...
where cargo >nul 2>nul
if errorlevel 1 (
    echo.
    echo Rust is not installed. Install it from https://rustup.rs and try again.
    pause
    exit /b 1
)
cargo build --release --bin client --bin server
if errorlevel 1 (
    echo.
    echo The build failed - see the messages above.
    pause
    exit /b 1
)

start "" "target\release\client.exe" --menu
