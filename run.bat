@echo off
setlocal
title Craftistory
cd /d "%~dp0craftistory-app"
if errorlevel 1 goto project_dir_failed

rem rustup puts cargo here; add it to PATH for this window if it is missing.
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
where cargo >nul 2>nul
if errorlevel 1 goto no_rust
if not exist "Cargo.toml" goto project_dir_failed
if not exist "%~dp0craftistory-core\Cargo.toml" goto project_dir_failed
if not exist "%~dp0craftistory-app\Cargo.lock" goto lock_missing
if not exist "%~dp0craftistory-core\Cargo.lock" goto lock_missing

echo Building Craftistory - v0.83-beta.3...
rem Keep older executables and their data intact. Launch only after a successful new build and copy.

if not exist "%~dp0craftistory-app\target" echo Cache not found: the first build downloads and compiles everything (slow). Keep the craftistory-app folder between builds.
cargo build --locked --release --bin craftistory-app --target-dir "%~dp0craftistory-app\target"
if errorlevel 1 goto build_failed
rem MCP is embedded in Craftistory.exe and launched only by the --mcp flag.
if not exist "target\release\craftistory-app.exe" goto exe_missing
copy /y "target\release\craftistory-app.exe" "%~dp0Craftistory.exe" >nul
if errorlevel 1 goto copy_failed

echo v0.83-beta.3>"%~dp0BUILD_VERSION.txt"
if errorlevel 1 goto version_failed
echo.
echo Done: Craftistory.exe (v0.83-beta.3)
echo MCP is embedded, read-only and opt-in via --mcp; see docs\MCP-RU.md for configuration.
echo Starting Craftistory...
start "" "%~dp0Craftistory.exe"
if errorlevel 1 goto launch_failed
goto finish

:no_rust
echo.
echo Rust is not installed.
echo 1. Open https://rustup.rs and run rustup-init.exe with default options.
echo 2. When asked, allow installing Visual Studio C++ Build Tools.
echo 3. Close this window, open a new one and run run.bat again.
goto finish

:project_dir_failed
echo.
echo ERROR: A craftistory-app or craftistory-core folder/Cargo.toml was not found.
echo Make sure run.bat is next to the craftistory-app folder.
goto finish

:lock_missing
echo.
echo ERROR: Cargo.lock missing. Restore both lockfiles from the same source archive.
echo Locked builds do not resolve different dependency versions.
goto finish

:build_failed
echo.
echo ERROR: Cargo build failed with exit code %errorlevel%.
echo No executable will be launched from this failed build; older files remain intact.
echo Copy the error text above and send it.
goto finish

:exe_missing
echo.
echo ERROR: Build finished but the executable was not found.
goto finish

:copy_failed
echo.
echo ERROR: Could not copy the newly built EXE.
goto finish

:version_failed
echo.
echo ERROR: Could not write BUILD_VERSION.txt.
goto finish

:launch_failed
echo.
echo ERROR: Windows could not start Craftistory.exe.
goto finish

:finish
echo.
echo The build window will remain open until you press a key.
pause
endlocal
