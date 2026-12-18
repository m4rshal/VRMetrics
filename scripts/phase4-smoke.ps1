$ErrorActionPreference='Stop'
. "$PSScriptRoot/measure-desktop.ps1"
$bin=Join-Path $PSScriptRoot '..\target\debug'
$old=$env:VRMETRICS_TEST_ID
$log=Join-Path $bin "phase4-$PID.log"
function Wait-PhaseStep($step) {
    for($i=0;$i -lt 100;$i++){
        $text=Get-Content $log -Raw
        if($text -match "step=$step "){return}
        if($app.HasExited){break}
        Start-Sleep -Milliseconds 250
    }
    throw "Missing step $step"
}
try{
    $env:VRMETRICS_TEST_ID=[string]$PID
    $app=Start-Process "$bin\vrmetrics-desktop.exe" -ArgumentList '--login','--phase4-smoke' -PassThru -RedirectStandardError $log
    [void]$app.Handle
    Wait-PhaseStep 0
    Measure-DesktopIdle $app debug visible
    Wait-PhaseStep 2
    Measure-DesktopIdle $app debug hidden
    if(!$app.WaitForExit(35000)){throw 'Exit timeout'}
    $app.WaitForExit()
    Write-Output "Dashboard exit code=$($app.ExitCode)"
    $logText=Get-Content $log -Raw
    foreach($pattern in @('step=0 tray=true visible=true .*connected=true','step=2 tray=true visible=false renders=(\d+)[\s\S]*step=3 tray=true visible=false renders=\1 ','step=4 tray=true visible=true .*cpu_points=[1-9]\d+ paths=[1-9]\d*','step=6 .*connected=true Collector running','step=7 .*connected=false Collector stopped','step=8 .*connected=true Collector running','Collector survived dashboard exit')){
        if($logText -notmatch $pattern){throw "Missing $pattern"}
    }
    if($app.ExitCode -ne 0){throw "Invalid exit code $($app.ExitCode)"}
}finally{
    $env:VRMETRICS_TEST_ID=$old
    if(Test-Path $log){Get-Content $log}
}
