# Only for clean, disposable Windows runners. Never touch a developer's install.
$ErrorActionPreference = "Stop"
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:VELO_RUNNER_TYPE -ne 'github-hosted') {
    throw 'Expected a GitHub-hosted runner'
}
$setup = (Get-Item dist/Velo-Setup-*-x64.exe).FullName
$version = (Get-Item target/velo-payload/velo.exe).VersionInfo.FileVersion
$dir = "$env:LOCALAPPDATA\Programs\Velo"
$arp = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Velo'
$run = 'HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run'
$marker = "$env:LOCALAPPDATA\velo\upgrade-probe.txt"
function Get-VeloStartup {
    # Registry.GetValue returns the supplied default for an absent value.
    # Access errors still terminate the test.
    [Microsoft.Win32.Registry]::GetValue($run, 'Velo', $null)
}
$startup = Get-VeloStartup
function Invoke-QuietSetup($File, $Arguments) {
    $process = Start-Process -FilePath $File -ArgumentList $Arguments -WindowStyle Hidden -PassThru
    if (!$process.WaitForExit(90000)) { throw 'Unattended setup timed out' }
    if ($process.ExitCode -ne 0) { throw "Unattended setup exited $($process.ExitCode)" }
}
function Test-VeloInstall {
    $record = Get-ItemProperty -LiteralPath $arp
    if ($record.DisplayName -ne 'Velo' -or $record.DisplayVersion -ne $version -or $record.Publisher -ne 'Ruchin Audichya') { throw 'Wrong registration' }
    if ($record.QuietUninstallString -ne ('"{0}\uninstall.exe" --uninstall --quiet' -f $dir)) { throw 'Wrong quiet uninstall command' }
    if ((Get-Item "$dir\velo.exe").VersionInfo.FileVersion -ne $version) { throw 'Wrong payload version' }
    if ((Get-VeloStartup) -ne $startup) { throw 'Silent install changed startup' }
}
function Test-VeloRemoval {
    Invoke-QuietSetup "$dir\uninstall.exe" '--uninstall --quiet'
    for ($i=0; $i -lt 30 -and (Test-Path $dir); $i++) { Start-Sleep -Seconds 1 }
    if (Test-Path $arp) { throw 'Silent uninstall left an Apps & Features record' }
    if (Test-Path $dir) {
        Get-ChildItem -Force -LiteralPath $dir | Select-Object Name,Length | Out-Host
        throw 'Silent uninstall left its installation directory'
    }
    if ((Get-Content $marker) -ne 'synthetic marker') { throw 'Profile marker lost' }
}
if ((Test-Path $dir) -or (Test-Path $arp)) { throw 'Expected a clean runner' }
Invoke-QuietSetup $setup '--quiet'
Test-VeloInstall
New-Item -ItemType Directory -Force (Split-Path $marker) | Out-Null
Set-Content $marker 'synthetic marker'
Test-VeloRemoval
$old = "$env:RUNNER_TEMP/Velo-Setup-1.7.2-x64.exe"
Invoke-WebRequest https://github.com/Ruchin-Audichya/velo/releases/download/v1.7.2/Velo-Setup-1.7.2-x64.exe -OutFile $old
if ((Get-FileHash $old).Hash -ne 'cde5fb496dfc567e2b60860714f9e266b62aa0a1c70932b74cbe31b8d70622a6') { throw 'Unexpected 1.7.2 installer' }
Invoke-QuietSetup $old '--quiet'
if ((Get-Item "$dir\velo.exe").VersionInfo.FileVersion -ne '1.7.2') { throw 'Wrong baseline' }
$startup = Get-VeloStartup
Invoke-QuietSetup $setup '--quiet'
Test-VeloInstall
Test-VeloRemoval
