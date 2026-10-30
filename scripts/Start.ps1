# Starts AnnexPrime for development from one PowerShell terminal. It asks what to start;
# Enter takes the default. Ctrl+C stops everything it started.
#   .\scripts\Start.ps1            ask each question
#   .\scripts\Start.ps1 -Defaults  take every default: databases, Windows MongoDB, frontend on this
#                                  PC's network address over HTTPS, backend with air
# Ports, the WSL distribution and the network address default to FRONTEND_PORT, WSL_DISTRO and HOST_IP in .env.
[CmdletBinding()]
param([switch]$Defaults, [string]$HostIp, [int]$Port, [string]$Distribution)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\Common.ps1"

# Every setting lives in the project's .env; missing ones are added (with a random Redis password) and never printed.
$settings = Sync-Env
if (-not $Port) { $Port = [int]$settings.FRONTEND_PORT }
if (-not $Port) { $Port = 5173 }
if (-not $Distribution) { $Distribution = $settings.WSL_DISTRO }
if (-not $Distribution) { $Distribution = 'Ubuntu' }

# What to start.
$databases = @()
if (YesNo 'Start the databases?') { $databases = @(AskMany 'Which databases?' @('MongoDB', 'Redis (Docker container annexprime-redis-1)', 'Qdrant search (Docker container qdrant)')) }
$run = Ask 'What should run?' @('Frontend and backend', 'Frontend only', 'Backend only', 'Nothing else') 0
$frontend = $run -eq 0 -or $run -eq 1
$backend = $run -eq 0 -or $run -eq 2
$mongo = 0
if ($databases -contains 0 -or $backend) { $mongo = Ask 'Which MongoDB?' @('Windows MongoDB service (127.0.0.1:27017)', 'Docker container annexprime-mongo-1 in WSL (127.0.0.1:27018)') 0 }
$network = $true
if ($frontend) { $network = (Ask 'Where should the frontend listen?' @("This PC's network address, over HTTPS (phones and tablets on the Wi-Fi, camera scanning)", 'This PC only (http://localhost)') 0) -eq 0 }
$air = $true
if ($backend) { $air = (Ask 'How should the backend run?' @('With air (rebuilds and restarts on every Go change)', 'go run (once)') 0) -eq 0 }

$docker = $false
# The API stops at once without a replica set, so the Windows MongoDB is checked whenever it is used;
# until it is set up (once, as administrator), this run can use the Docker container instead.
if ($mongo -eq 0 -and ($databases -contains 0 -or $backend)) {
    try { Start-WindowsMongo }
    catch {
        Write-Host $_.Exception.Message -ForegroundColor Yellow
        if (-not (YesNo 'Use the Docker MongoDB container (annexprime-mongo-1) this time?' $true)) { throw }
        $mongo = 1
        $databases += 0
    }
}
if ($mongo -eq 1 -and $databases -contains 0) { Start-Container 'annexprime-mongo-1'; Wait-Healthy 'annexprime-mongo-1'; $docker = $true }
if ($databases -contains 1) { Start-Container 'annexprime-redis-1'; Wait-Healthy 'annexprime-redis-1'; $docker = $true }
if ($databases -contains 2) {
    if (Invoke-Docker 'docker start qdrant >/dev/null 2>&1') { Write-Host 'Started qdrant'; $docker = $true }
    else { Write-Host 'Qdrant container not found; search falls back to MongoDB.' -ForegroundColor Yellow }
}

$HostIp = Get-HostIp ($HostIp, $settings.HOST_IP | Where-Object { $_ } | Select-Object -First 1)
if ($frontend -and $network -and -not $HostIp) { throw 'Could not find this PC''s network address. Run again with -HostIp 192.168.x.x, or set HOST_IP in .env' }

$processes = @()
$keepAlive = $null
try {
    # Docker in WSL stops when WSL goes idle; a sleeping WSL process keeps it running.
    if ($docker -and ($frontend -or $backend -or $run -eq 3)) { $keepAlive = Start-Process wsl.exe -ArgumentList '-d', $Distribution, '--', 'sleep', 'infinity' -WindowStyle Hidden -PassThru }
    # The API accepts changes only from these browser origins: this PC, plain or HTTPS, and the network address.
    $origins = @("http://localhost:$Port", "https://localhost:$Port")
    if ($HostIp) { $origins += "https://${HostIp}:$Port" }
    $env:APP_ORIGIN = $origins -join ','
    if ($mongo -eq 0) { $env:MONGODB_URI = $settings.MONGODB_WINDOWS_URI }
    else { $env:MONGODB_URI = $settings.MONGODB_DOCKER_URI }
    if ($backend) {
        Copy-DevDatabase $env:MONGODB_URI $settings.MONGODB_DATABASE $settings.DEV_MONGODB_DATABASE
        $airExe = (Get-Command air -ErrorAction SilentlyContinue).Source
        if (-not $airExe -and (Test-Path -LiteralPath "$env:USERPROFILE\go\bin\air.exe")) { $airExe = "$env:USERPROFILE\go\bin\air.exe" }
        if ($air -and -not $airExe) { Write-Host 'air is not installed (go install github.com/air-verse/air@latest); using go run.' -ForegroundColor Yellow; $air = $false }
        if ($air) { $processes += Start-Process $airExe -WorkingDirectory (Join-Path $root 'backend') -NoNewWindow -PassThru }
        else { $processes += Start-Process go -ArgumentList 'run', './cmd/server' -WorkingDirectory (Join-Path $root 'backend') -NoNewWindow -PassThru }
    }
    if ($frontend) {
        $viteArgs = @('run', 'dev', '--', '--port', $Port, '--strictPort')
        if ($network) {
            $tls = Get-Certificate $HostIp
            $env:ANNEX_TLS_CERT = $tls.Cert
            $env:ANNEX_TLS_KEY = $tls.Key
            $viteArgs += @('--host', '0.0.0.0')
        }
        $processes += Start-Process npm.cmd -ArgumentList $viteArgs -WorkingDirectory (Join-Path $root 'frontend') -NoNewWindow -PassThru
        Write-Host ''
        if ($network) {
            Write-Host "  On this PC:                     https://localhost:$Port"
            Write-Host "  Phones and tablets on the Wi-Fi: https://${HostIp}:$Port"
            Write-Host 'Each browser warns about the certificate the first time: choose Advanced, then continue to the site.'
            Write-Host "If phones cannot connect, allow Node.js through Windows Firewall on Private networks, or run once as administrator:"
            Write-Host "  New-NetFirewallRule -DisplayName 'AnnexPrime $Port' -Direction Inbound -Protocol TCP -LocalPort $Port -Action Allow -Profile Private"
        } else { Write-Host "  Open http://localhost:$Port" }
    }
    if ($processes) { Write-Host 'Press Ctrl+C to stop everything.'; Wait-Process -Id ($processes | ForEach-Object Id) }
    elseif ($keepAlive) { Write-Host 'Databases are running. Press Ctrl+C to stop keeping WSL awake.'; Wait-Process -Id $keepAlive.Id }
}
finally {
    foreach ($process in @($processes + $keepAlive)) {
        # A child that already exited makes taskkill print an error; it is harmless, so cmd hides it.
        if ($process -and -not $process.HasExited) { & cmd.exe /c "taskkill /PID $($process.Id) /T /F >nul 2>&1" }
    }
    # Leave this terminal as it was.
    Remove-Item Env:APP_ORIGIN, Env:MONGODB_URI, Env:ANNEX_TLS_CERT, Env:ANNEX_TLS_KEY -ErrorAction SilentlyContinue
}
