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
function Measure-DesktopIdle($Process, $Profile, $State) {
    Start-Sleep -Seconds 3
    $Process.Refresh()
    $initial = $Process.TotalProcessorTime.TotalSeconds
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $samples = foreach ($i in 1..5) {
        Start-Sleep -Seconds 1
        $filter = "Name LIKE 'pid_$($Process.Id)_%'"
        $engines = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Filter $filter |
            Where-Object { $_.Name.StartsWith("pid_$($Process.Id)_") -and $null -ne $_.UtilizationPercentage }
        $memory = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -Filter $filter |
            Where-Object { $_.Name.StartsWith("pid_$($Process.Id)_") -and $null -ne $_.DedicatedUsage }
        $Process.Refresh()
        if ($Process.HasExited) { throw 'Unexpected exit' }
        [pscustomobject]@{
            RAM = $Process.WorkingSet64 / 1MB
            GPU = $(if ($engines) { ($engines | Measure-Object UtilizationPercentage -Maximum).Maximum })
            VRAM = $(if ($memory) { ($memory | Measure-Object DedicatedUsage -Sum).Sum / 1MB })
        }
    }
    $cpu = ($Process.TotalProcessorTime.TotalSeconds - $initial) * 100 / $clock.Elapsed.TotalSeconds / [Environment]::ProcessorCount
    [pscustomobject]@{
        Build = $Profile
        State = $State
        CPU_pct = [math]::Round($cpu, 4)
        RAM_MiB = [math]::Round(($samples | Measure-Object RAM -Average).Average, 2)
        GPU_pct = $(if (@($samples.GPU | Where-Object { $null -ne $_ }).Count -eq 5) { ($samples | Measure-Object GPU -Average).Average })
        VRAM_MiB = $(if (@($samples.VRAM | Where-Object { $null -ne $_ }).Count -eq 5) { [math]::Round(($samples | Measure-Object VRAM -Average).Average, 2) })
    }
}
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
