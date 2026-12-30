@echo off
setlocal EnableExtensions DisableDelayedExpansion
rem Build once, then package the same binaries as Setup and a portable ZIP.
set "PROFILE=release"
set "BUILD_FLAGS=--release"
if not "%~2"=="" goto :usage
if /i "%~1"=="debug" (
    set "PROFILE=debug"
    set "BUILD_FLAGS="
) else if not "%~1"=="" if /i not "%~1"=="release" goto :usage

pushd "%~dp0" || exit /b 1
set "TEMP=%CD%\.temp"
if not exist "%TEMP%\" mkdir "%TEMP%" || goto :failed
set "TMP=%TEMP%"
set "TMPDIR=%TEMP%"
set "ZIG_GLOBAL_CACHE_DIR=%TEMP%\zig"
set "ZIG_LOCAL_CACHE_DIR=%TEMP%\zig-local"
if not defined CARGO_HOME set "CARGO_HOME=%TEMP%\cargo"
set "CARGO_TARGET_DIR=%CD%\target"
set "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=rust-lld"
set "CARGO_PROFILE_DEV_DEBUG=0"
set /a "CARGO_BUILD_JOBS=NUMBER_OF_PROCESSORS/2"
if %CARGO_BUILD_JOBS% lss 1 set "CARGO_BUILD_JOBS=1"

where zig.exe >nul 2>nul
if errorlevel 1 if exist "P:\Tools\zig-x86_64-windows-0.17.1\zig.exe" set "PATH=P:\Tools\zig-x86_64-windows-0.17.1;%PATH%"
where zig.exe >nul 2>nul
if errorlevel 1 (
    echo dist.bat: Zig not found. Add zig.exe to PATH. 1>&2
    goto :failed
)

echo Building Bratan ^(%PROFILE%^)...
cargo build --locked %BUILD_FLAGS% -p bratan-client -p bratan-cli || goto :failed
echo Packaging installer and portable ZIP...
rem Let Windows PowerShell load its own modules when called from PowerShell 7.
set "PSModulePath="
powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "scripts\build-installer.ps1" -Profile %PROFILE% -NoBuild || goto :failed
popd
exit /b 0

:failed
popd
exit /b 1

:usage
echo Usage: dist.bat [release^|debug] 1>&2
exit /b 1
