@echo off
setlocal
title Writer World
cd /d "%~dp0writer-world-app"
if errorlevel 1 goto project_dir_failed

rem rustup puts cargo here; add it to PATH for this window if it is missing.
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
where cargo >nul 2>nul
if errorlevel 1 goto no_rust
if not exist "Cargo.toml" goto project_dir_failed
if not exist "%~dp0writer-world-core\Cargo.toml" goto project_dir_failed
if not exist "%~dp0writer-world-app\Cargo.lock" goto lock_missing
if not exist "%~dp0writer-world-core\Cargo.lock" goto lock_missing

echo Building Writer World - v0.81-beta.3...
rem Remove the old EXE so a failed build cannot launch a stale version.
if exist "%~dp0WriterWorld.exe" del /q "%~dp0WriterWorld.exe"
if errorlevel 1 goto build_failed
if exist "%~dp0worldwriter-mcp.exe" del /q "%~dp0worldwriter-mcp.exe"
if errorlevel 1 goto build_failed
if exist "%~dp0BUILD_VERSION.txt" del /q "%~dp0BUILD_VERSION.txt"
if errorlevel 1 goto build_failed

if not exist "%~dp0writer-world-app\target" echo Cache not found: the first build downloads and compiles everything (slow). Keep the writer-world-app folder between builds.
cargo build --locked --release --bin writer-world-app --target-dir "%~dp0writer-world-app\target"
if errorlevel 1 goto build_failed
rem Separate console server: build it, but never start it automatically.
cargo build --locked --release --manifest-path "%~dp0writer-world-core\Cargo.toml" --bin worldwriter-mcp --target-dir "%~dp0writer-world-core\target"
if errorlevel 1 goto build_failed
if not exist "target\release\writer-world-app.exe" goto exe_missing
if not exist "%~dp0writer-world-core\target\release\worldwriter-mcp.exe" goto exe_missing
copy /y "target\release\writer-world-app.exe" "%~dp0WriterWorld.exe" >nul
if errorlevel 1 goto copy_failed
copy /y "%~dp0writer-world-core\target\release\worldwriter-mcp.exe" "%~dp0worldwriter-mcp.exe" >nul
if errorlevel 1 goto copy_failed

echo v0.81-beta.3>"%~dp0BUILD_VERSION.txt"
if errorlevel 1 goto version_failed
echo.
echo Done: WriterWorld.exe and worldwriter-mcp.exe (v0.81-beta.3)
echo MCP is read-only and opt-in; see docs\MCP-RU.md for configuration.
echo Starting Writer World...
start "" "%~dp0WriterWorld.exe"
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
echo ERROR: A writer-world-app or writer-world-core folder/Cargo.toml was not found.
echo Make sure run.bat is next to the writer-world-app folder.
goto finish

:lock_missing
echo.
echo ERROR: Cargo.lock missing. Restore both lockfiles from the same source archive.
echo Locked builds do not resolve different dependency versions.
goto finish

:build_failed
echo.
echo ERROR: Cargo build failed with exit code %errorlevel%.
echo The old EXE was removed to prevent running stale code.
echo Copy the error text above and send it.
goto finish

:exe_missing
echo.
echo ERROR: Build finished but one or both executables were not found.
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
echo ERROR: Windows could not start WriterWorld.exe.
goto finish

:finish
echo.
echo The build window will remain open until you press a key.
pause
endlocal
