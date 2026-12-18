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
