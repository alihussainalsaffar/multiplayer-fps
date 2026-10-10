@echo off
rem Maze Wars (basic version): a small menu to build and start the game
rem without typing cargo commands. Needs Rust: https://rustup.rs
cd /d "%~dp0"

:menu
cls
echo ==========================================
echo              MAZE WARS - basic
echo ==========================================
echo.
echo   1. Start a server - level 1 (easy)
echo   2. Start a server - level 2 (medium)
echo   3. Start a server - level 3 (hard)
echo   4. Join a game (client)
echo   5. Play on this computer (server level 1 + client)
echo   6. Rebuild the game
echo   0. Exit
echo.
set "choice="
set /p "choice=Choose a number and press Enter: "

if "%choice%"=="1" call :server 1 & goto menu
if "%choice%"=="2" call :server 2 & goto menu
if "%choice%"=="3" call :server 3 & goto menu
if "%choice%"=="4" call :client & goto menu
if "%choice%"=="5" call :server 1 & call :client & goto menu
if "%choice%"=="6" call :build force & goto menu
if "%choice%"=="0" exit /b 0
goto menu

:server
call :build || exit /b 1
start "Maze Wars server - level %1" cmd /k "target\release\server.exe --level %1"
timeout /t 1 /nobreak >nul
exit /b 0

:client
call :build || exit /b 1
echo.
echo The client asks for the server's IP address (Enter alone = this computer)
echo and your name, then opens the game window.
start "Maze Wars client" cmd /k "target\release\client.exe"
exit /b 0

:build
if "%1"=="" if exist "target\release\client.exe" if exist "target\release\server.exe" exit /b 0
where cargo >nul 2>nul
if errorlevel 1 (
    echo Rust is not installed. Install it from https://rustup.rs and try again.
    pause
    exit /b 1
)
echo Building Maze Wars...
cargo build --release
if errorlevel 1 (
    echo The build failed - see the messages above.
    pause
    exit /b 1
)
exit /b 0
