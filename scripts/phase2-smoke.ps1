$ErrorActionPreference='Stop'
$bin=Join-Path $PWD 'target\debug'
if (Get-Process vrmetrics-cli,vrmetrics-desktop -ErrorAction SilentlyContinue) {throw 'Existing VRMetrics process'}
function Start-TestCollector {
 Start-Process "$bin\vrmetrics-cli.exe" -ArgumentList '--run-for','70' -PassThru -WindowStyle Hidden
}
function Start-TestDesktop($name) {
 $app=Start-Process "$bin\vrmetrics-desktop.exe" -PassThru -RedirectStandardError "$bin\$name.log" -RedirectStandardOutput "$bin\$name-stdout.log"
 [void]$app.Handle
 return $app
}
function Wait-CollectorState($name,$pattern) {
 for($i=0;$i -lt 40;$i++){
 Start-Sleep -Milliseconds 300
 $log=Get-Content -Raw "$bin\$name.log"
 if ($log -match $pattern){Write-Output $pattern; return}
 }
 throw "Connection timeout $name $pattern"
}
function Close-TestDesktop($app) {
 $app.Refresh()
 if (!$app.CloseMainWindow()){throw 'No GUI window'}
 if (!$app.WaitForExit(8000)){throw 'GUI close timeout'}
 $app.WaitForExit()
 Write-Output "GUI exit code=$($app.ExitCode)"
 if ($app.ExitCode -ne 0){throw 'GUI exit failed'}
}
$owned=@()
try{
 $gui=Start-TestDesktop 'phase2-a'
 $owned+=$gui
 Start-Sleep 3
 $gui.Refresh()
 if(!$gui.MainWindowHandle -or !$gui.Responding){throw 'No window'}
 $duplicate=Start-TestDesktop 'phase2-dup'
 $owned+=$duplicate
 if(!$duplicate.WaitForExit(4000) -or $duplicate.ExitCode -eq 0){throw 'GUI duplicate accepted'}
 $collector=Start-TestCollector
 $owned+=$collector
 Wait-CollectorState 'phase2-a' 'Collector connected'
 $collector.Kill()
 $collector.WaitForExit()
 Wait-CollectorState 'phase2-a' 'Collector disconnected'
 $collector=Start-TestCollector
 $owned+=$collector
 Wait-CollectorState 'phase2-a' '(?s)disconnected.*Collector connected'
 Close-TestDesktop $gui
 if($collector.HasExited){throw 'Host stopped on GUI exit'}
 $gui=Start-TestDesktop 'phase2-b'
 $owned+=$gui
 Wait-CollectorState 'phase2-b' 'Collector connected'
 $gui.Kill()
 $gui.WaitForExit()
 if($collector.HasExited){throw 'Host stopped on GUI crash'}
 Start-Sleep 1
 $gui=Start-TestDesktop 'phase2-c'
 $owned+=$gui
 Wait-CollectorState 'phase2-c' 'Collector connected'
 Close-TestDesktop $gui
 if($collector.HasExited){throw 'Host exited'}
 Write-Output "Collector still running PID $($collector.Id)"
 Get-ChildItem "$bin\phase2-*-stdout.log" | Select-Object Name,Length
}finally{
 foreach($proc in $owned){if(!$proc.HasExited){$proc.Kill();$proc.WaitForExit()}}
}
