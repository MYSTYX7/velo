# Run with pwsh on Windows against a velo-gui unit test executable.
param(
    [Parameter(Mandatory)][string]$Fixture,
    [ValidateSet('group','photos')][string]$Mode = 'group',
    [ValidateRange(1,3600)][int]$Seconds = 12
)
$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $Fixture).Path
$profileDir = New-Item -ItemType Directory -Path (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
$settings = @{
    LOCALAPPDATA = $profileDir.FullName
    APPDATA = $profileDir.FullName
    VELO_VISUAL_REVIEW = 'synthetic'
    VELO_REVIEW_PASSIVE = '1'
    VELO_REVIEW_CHAT = 'group'
    VELO_REVIEW_WIDTH = '1140'
}
if ($Mode -eq 'photos') { $settings.VELO_REVIEW_PHOTOS = '1' }
$watch = [Diagnostics.Stopwatch]::StartNew()
$process = Start-Process -WindowStyle Hidden -PassThru -FilePath $exe -Environment $settings -ArgumentList '--ignored','--exact','app::desktop_review::synthetic_desktop','--nocapture' -RedirectStandardError "$profileDir/stderr.txt" -RedirectStandardOutput "$profileDir/stdout.txt"
try {
    for ($i=1; $i -le $Seconds; $i++) {
        Start-Sleep -Seconds 1
        $process.Refresh()
        if ($process.HasExited) { throw "Fixture exited. See $profileDir" }
        [pscustomobject]@{
            Fixture = [IO.Path]::GetFileName($exe)
            Mode = $Mode
            Sample = $i
            ElapsedMs = $watch.ElapsedMilliseconds
            PrivateBytes = $process.PrivateMemorySize64
            WorkingSet = $process.WorkingSet64
            PeakWorkingSet = $process.PeakWorkingSet64
            CpuMs = $process.TotalProcessorTime.TotalMilliseconds
        }
    }
} finally {
    if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
    $process.Dispose()
}
