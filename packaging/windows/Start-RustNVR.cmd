@echo off
setlocal

set "APP_DIR=%~dp0"
if "%APP_DIR:~-1%"=="\" set "APP_DIR=%APP_DIR:~0,-1%"

if exist "%APP_DIR%\ffmpeg\ffmpeg.exe" set "PATH=%APP_DIR%\ffmpeg;%PATH%"

set "DATA_DIR=%LOCALAPPDATA%\RustNVR"
set "CONFIG_FILE=%DATA_DIR%\config.toml"
set "RECORDINGS_DIR=%DATA_DIR%\recordings"

if not exist "%DATA_DIR%" mkdir "%DATA_DIR%"
if not exist "%RECORDINGS_DIR%" mkdir "%RECORDINGS_DIR%"

if not exist "%CONFIG_FILE%" (
    echo Creating default configuration in "%CONFIG_FILE%"...
    (
        echo # RustNVR configuration. See config.example.toml in the installation folder for all options.
        echo.
        echo [storage]
        echo recordings_dir = '%RECORDINGS_DIR%'
        echo.
        echo [web]
        echo enabled = true
        echo listen = "127.0.0.1:8080"
        echo static_dir = '%APP_DIR%\web\dist'
    ) > "%CONFIG_FILE%"
)

echo Starting RustNVR (web interface: http://127.0.0.1:8080)
echo Press Ctrl+C to stop.
"%APP_DIR%\rustnvr.exe" run -c "%CONFIG_FILE%"
