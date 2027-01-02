# A bounded message-loop smoke, not a physical-mouse or interactive GUI QA.
param(
    [Parameter(Mandatory=$true)][string]$Executable
)
$ErrorActionPreference = 'Stop'
$process = $null
$start = [Diagnostics.Stopwatch]::StartNew()
try {
    $hostProcess = Get-Process -Id $PID
    Write-Output ("Session: {0}; UserInteractive: {1}" -f $hostProcess.SessionId,[Environment]::UserInteractive)
    if ($hostProcess.SessionId -eq 0 -or -not [Environment]::UserInteractive) {
        throw 'BLOCKED: native desktop unavailable; startup cannot be certified.'
    }
    $process = Start-Process -FilePath $Executable -WorkingDirectory $env:TEMP -PassThru
    Write-Output ("Started exact PID {0}" -f $process.Id)
    if (-not $process.WaitForInputIdle(45000)) {
        throw 'Packaged EXE did not reach input idle in 45 seconds.'
    }
    do {
        $process.Refresh()
        if ($process.HasExited) { throw "Packaged EXE exited early with code $($process.ExitCode)." }
        if ($process.MainWindowHandle -ne [IntPtr]::Zero -and $process.Responding) { break }
        Start-Sleep -Milliseconds 250
    } while ($start.Elapsed.TotalSeconds -lt 55)
    if ($process.MainWindowHandle -eq [IntPtr]::Zero -or -not $process.Responding) {
        throw 'Packaged EXE did not expose a responsive main window in 55 seconds.'
    }
    Write-Output ("MainWindowHandle={0}; title={1}; responding={2}" -f $process.MainWindowHandle,$process.MainWindowTitle,$process.Responding)
    if ($process.MainWindowTitle -notlike '*Craftistory*') { throw 'Packaged EXE did not expose the Craftistory product title.' }
    # Verify a second refresh on the same live process before requesting close.
    Start-Sleep -Milliseconds 1000
    $process.Refresh()
    if ($process.HasExited -or $process.MainWindowHandle -eq [IntPtr]::Zero -or -not $process.Responding) {
        throw 'Main window did not remain responsive.'
    }
    if (-not $process.CloseMainWindow()) { throw 'Packaged EXE refused the native close request.' }
    if (-not $process.WaitForExit(10000)) { throw 'Packaged EXE did not close in ten seconds.' }
    if ($process.ExitCode -ne 0) { throw "Packaged EXE returned $($process.ExitCode)." }
    Write-Output 'PASS: packaged EXE input-idle, responsive main window, graceful close; no manual mouse test.'
} finally {
    if ($null -ne $process) {
        if (-not $process.HasExited) {
            # Never enumerate/kill unrelated processes or window titles.
            $process.Kill()
            if (-not $process.WaitForExit(5000)) { throw 'Exact startup-smoke process did not terminate.' }
        }
        $process.Dispose()
    }
}
