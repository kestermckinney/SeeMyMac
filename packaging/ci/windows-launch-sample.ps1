# Launches see_my_mac.exe builds in turn and records, for each launch: time to the first window
# frame (SEEMYMAC_LAUNCH_TIMING), then CPU time and memory after it has sat idle. Used to compare
# the x86 and x64 builds (PERFORMANCE_PLAN.md W1). Prints one CSV row per launch.
#
#   windows-launch-sample.ps1 -Exe x86=path\to\i686.exe,x64=path\to\x86_64.exe -Runs 10 -IdleSeconds 8
#
# The builds are interleaved (x86, x64, x86, ...) so drift on the machine affects both alike. The
# app uses the signed-in user's saved connections and settings, as a normal launch does.

param(
    [Parameter(Mandatory)][string[]]$Exe,
    [int]$Runs = 10,
    [int]$IdleSeconds = 8,
    [int]$TimeoutSeconds = 30
)

$ErrorActionPreference = 'Stop'
$builds = [ordered]@{}
foreach ($pair in ($Exe -split ',')) {
    $name, $path = $pair -split '=', 2
    if (-not (Test-Path $path)) { throw "Missing $path." }
    $builds[$name] = (Resolve-Path $path).Path
}
$work = Join-Path ([IO.Path]::GetTempPath()) "seemymac-launch-$PID"
New-Item -ItemType Directory -Force $work | Out-Null
$env:SEEMYMAC_LAUNCH_TIMING = '1'

'build,run,first_window_frame_ms,font_lookup_ms,window_icon_ms,store_load_ms,idle_cpu_ms,working_set_mb,peak_working_set_mb,private_mb'
for ($run = 1; $run -le $Runs; $run++) {
    foreach ($name in $builds.Keys) {
        $err = Join-Path $work "$name-$run.err"
        $p = Start-Process -FilePath $builds[$name] -PassThru -RedirectStandardError $err -RedirectStandardOutput (Join-Path $work "$name-$run.out")
        $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
        $frame = $null
        while (-not $frame -and (Get-Date) -lt $deadline -and -not $p.HasExited) {
            Start-Sleep -Milliseconds 100
            $hit = Select-String -Path $err -Pattern 'launch_timing first_window_frame_proxy ([0-9.]+) ms' -ErrorAction SilentlyContinue | Select-Object -First 1
            if ($hit) { $frame = [double]$hit.Matches[0].Groups[1].Value }
        }
        if (-not $frame) {
            $why = if ($p.HasExited) { "exited with code $($p.ExitCode)" } else { "no first frame within $TimeoutSeconds s" }
            if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
            Write-Warning "$name run $run $why. Last stderr lines:"
            Get-Content $err -Tail 15 -ErrorAction SilentlyContinue | ForEach-Object { Write-Warning "  $_" }
            "$name,$run,,,,,,,,"
            continue
        }
        $p.Refresh()
        $cpuAtFrame = $p.TotalProcessorTime.TotalMilliseconds
        Start-Sleep -Seconds $IdleSeconds
        $p.Refresh()
        $event = {
            param($e)
            $m = Select-String -Path $err -Pattern "launch_timing $e ([0-9.]+) ms" -ErrorAction SilentlyContinue | Select-Object -First 1
            if ($m) { $m.Matches[0].Groups[1].Value } else { '' }
        }
        $idleCpu = $p.TotalProcessorTime.TotalMilliseconds - $cpuAtFrame
        '{0},{1},{2:F1},{3},{4},{5},{6:F1},{7:F1},{8:F1},{9:F1}' -f $name, $run, $frame,
            (& $event 'font_lookup_duration'), (& $event 'window_icon_duration'), (& $event 'store_load_duration'), $idleCpu,
            ($p.WorkingSet64 / 1MB), ($p.PeakWorkingSet64 / 1MB), ($p.PrivateMemorySize64 / 1MB)
        Stop-Process -Id $p.Id -Force
        $p.WaitForExit()
        Start-Sleep -Milliseconds 500
    }
}
Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
