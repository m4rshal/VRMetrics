$ErrorActionPreference = 'Stop'
if (-not ('WindowProbe' -as [type])) {
    Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class WindowProbe {
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr hwnd, int cmd);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
}
"@
}
. "$PSScriptRoot/measure-desktop.ps1"
foreach ($build in 'debug','release') {
    $app = Start-Process "$PSScriptRoot\..\target\$build\vrmetrics-desktop.exe" -PassThru
    $handle = [IntPtr]::Zero
    try {
        Start-Sleep -Seconds 3
        $app.Refresh()
        $handle = $app.MainWindowHandle
        if (![WindowProbe]::IsWindowVisible($handle)) { throw 'No visible window' }
        Measure-DesktopIdle $app $build 'visible'
        [void][WindowProbe]::ShowWindowAsync($handle, 0)
        Start-Sleep -Milliseconds 500
        if ([WindowProbe]::IsWindowVisible($handle)) { throw 'Hide failed' }
        Measure-DesktopIdle $app $build 'hidden'
    } finally {
        if (!$app.HasExited) {
            [void][WindowProbe]::ShowWindowAsync($handle, 5)
            Start-Sleep -Milliseconds 500
            $app.Refresh()
            $timer = [Diagnostics.Stopwatch]::StartNew()
            if (!$app.CloseMainWindow() -or !$app.WaitForExit(10000)) { throw 'Close failed' }
            Write-Information "$build exit_ms=$($timer.ElapsedMilliseconds) code=$($app.ExitCode)" -InformationAction Continue
        }
    }
}
