param([switch]$Load,[switch]$NoNvml,[int]$Count=12)
$ErrorActionPreference='Stop'
$bin=Join-Path $PSScriptRoot '..\target\debug'
$prior=$env:VRMETRICS_TEST_ID
$disabled=$env:VRMETRICS_DISABLE_NVML
$hostProcess=$null
$loadProcess=$null
try {
    $env:VRMETRICS_TEST_ID=[string]$PID
    if($NoNvml){$env:VRMETRICS_DISABLE_NVML='1'}else{$env:VRMETRICS_DISABLE_NVML=$null}
    $limit=15+3*$Count
    $hostProcess=Start-Process "$bin\vrmetrics-cli.exe" -ArgumentList '--run-for',$limit -WindowStyle Hidden -PassThru
    if($Load){
        $loadProcess=Start-Process ffmpeg.exe -ArgumentList "-hide_banner -loglevel error -nostdin -readrate 2 -f lavfi -i color=c=blue:size=1280x720:rate=60 -vf format=nv12,hwupload_cuda,scale_cuda=3840:2160:interp_algo=lanczos -t $($limit*2) -c:v h264_nvenc -preset p4 -f null -" -WindowStyle Hidden -PassThru
    }
    Start-Sleep 4
    $hostProcess.Refresh()
    $cpu=$hostProcess.TotalProcessorTime.TotalSeconds
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $samples=foreach($i in 1..$Count){
        Start-Sleep -Seconds 1
        if($hostProcess.HasExited -or ($Load -and $loadProcess.HasExited)){throw 'Early exit'}
        $smi=(& nvidia-smi --query-gpu=pci.bus_id,utilization.gpu,memory.used,temperature.gpu,power.draw,clocks.gr,clocks.mem,utilization.memory,fan.speed --format=csv,noheader,nounits)
        if($LASTEXITCODE -ne 0){throw 'nvidia-smi failed'}
        $start=New-Object Diagnostics.ProcessStartInfo
        $start.FileName="$bin\examples\system.exe"
        $start.Arguments='--snapshot'
        $start.UseShellExecute=$false
        $start.RedirectStandardError=$true
        $start.CreateNoWindow=$true
        $proc=[Diagnostics.Process]::Start($start)
        $rows=$proc.StandardError.ReadToEnd() -split '\r?\n'
        $proc.WaitForExit()
        if($proc.ExitCode -ne 0){throw 'Snapshot read failed'}
        foreach($name in 'cpu','disk','memory','network'){if(!($rows -match "^$name ")){throw "Missing $name"}}
        $hostProcess.Refresh()
        foreach($line in ($rows -match '^gpu ')){
            if($line -notmatch '"pci": "0000:([^"]+)"'){continue}
            $bus=$Matches[1]
            $match=@($smi | Where-Object {$_ -like "*:$bus,*"})
            if($match.Count -ne 1){continue}
            $ref=$match[0] -split ',\s*'
            $values=[ordered]@{bus=$bus;ram_mib=$hostProcess.WorkingSet64/1MB}
            foreach($m in [regex]::Matches($line,'"(\w+)": (?:Float|Integer)\(([\d.]+)\)')){
                $values[$m.Groups[1].Value]=[double]$m.Groups[2].Value
            }
            if($NoNvml -and $values.Contains('nvml_gpu_pct')){throw 'Unexpected NVML data'}
            $keys='gpu','used_mib','temp','power','clock','memory_clock','controller','fan'
            for($j=0;$j -lt $keys.Length;$j++){
                if($ref[$j+1] -match '^[\d.]+$'){$values["smi_"+$keys[$j]]=[double]$ref[$j+1]}
            }
            [pscustomobject]$values
        }
    }
    $hostProcess.Refresh()
    $cpuPct=($hostProcess.TotalProcessorTime.TotalSeconds-$cpu)*100/$clock.Elapsed.TotalSeconds/[Environment]::ProcessorCount
    if(!$samples){throw 'No PCI match'}
    foreach($group in ($samples | Group-Object bus)){
        if($group.Count -ne $Count){throw "Incomplete sample count $($group.Count) / $Count"}
        $summary=[ordered]@{pci=$group.Name;points=$group.Count;seconds=$clock.Elapsed.TotalSeconds;collector_cpu_pct=$cpuPct}
        foreach($key in ($group.Group[0].PSObject.Properties.Name | Where-Object {$_ -ne 'bus'})){
            $stats=$group.Group | Measure-Object -Property $key -Average
            if($stats.Count -eq $group.Count){$summary[$key]=$stats.Average}
        }
        [pscustomobject]$summary
    }
}finally{
    foreach($p in @($loadProcess,$hostProcess)){
        if($p -and !$p.HasExited){$p.Kill();$p.WaitForExit()}
    }
    $env:VRMETRICS_TEST_ID=$prior
    $env:VRMETRICS_DISABLE_NVML=$disabled
}