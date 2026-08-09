@echo off
setlocal
set CONFIG=%1
if "%CONFIG%"=="" set CONFIG=Debug
echo Building Telefact (%CONFIG%)...
cargo build --%CONFIG%
if %ERRORLEVEL%==0 (
    echo Build succeeded.
) else (
    echo Build failed.
)
pause
