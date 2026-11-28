# Shared by Start.ps1 (development) and the production scripts; dot-source it: . "$PSScriptRoot\Common.ps1"
# Functions read $Defaults (take every default) and $Distribution (the WSL distribution) from the caller.
$root = Split-Path -Parent $PSScriptRoot

function Ask([string]$question, [string[]]$choices, [int]$default = 0) {
    if ($Defaults) { return $default }
    Write-Host ''
    Write-Host $question -ForegroundColor Cyan
    for ($i = 0; $i -lt $choices.Count; $i++) {
        $mark = ''
        if ($i -eq $default) { $mark = '  (default)' }
        Write-Host ('  {0}. {1}{2}' -f ($i + 1), $choices[$i], $mark)
    }
    while ($true) {
        $answer = (Read-Host 'Number, or Enter for the default').Trim()
        if (-not $answer) { return $default }
        $n = 0
        if ([int]::TryParse($answer, [ref]$n) -and $n -ge 1 -and $n -le $choices.Count) { return $n - 1 }
    }
}
function YesNo([string]$question, [bool]$default = $true) {
    $d = 1
    if ($default) { $d = 0 }
    return (Ask $question @('Yes', 'No') $d) -eq 0
}

# Reads KEY=value lines; blank lines and # comments are skipped.
function Read-EnvFile([string]$path) {
    $map = [ordered]@{}
    if (Test-Path -LiteralPath $path) {
        foreach ($line in Get-Content -LiteralPath $path) {
            $text = $line.Trim().TrimStart([char]0xFEFF)
            if (-not $text -or $text.StartsWith('#') -or -not $text.Contains('=')) { continue }
            $key, $value = $text -split '=', 2
            $map[$key.Trim()] = $value.Trim()
        }
    }
    return $map
}
# Every setting and its default; .env itself says what each is for. There is no .env.example.
$EnvDefaults = [ordered]@{
    REDIS_PASSWORD = ''; API_ADDR = '127.0.0.1:8080'; APP_ENV = 'development'; APP_ORIGIN = 'http://localhost:5173'
    MONGODB_URI = 'mongodb://127.0.0.1:27017/?replicaSet=rs0&directConnection=true'; MONGODB_DATABASE = 'annexprime'
    DEV_MONGODB_DATABASE = 'annexprime_dev'; DEV_QDRANT_COLLECTION = 'annexprime_dev_records'; DEV_BACKUP_DIR = 'data/backups-dev'; DEV_LOG_DIR = 'data/logs-dev'
    SHOP_MONGODB_DATABASE = 'annexone_shop'; DEV_SHOP_MONGODB_DATABASE = 'annexone_shop_dev'; SHOP_UPLOAD_DIR = ''
    USE_REDIS = 'no'; USE_QDRANT = 'no'; USE_KAFKA = 'no'; KAFKA_BROKERS = '127.0.0.1:9092'; KAFKA_USER = 'annexprime'; KAFKA_PASSWORD = ''; REDIS_ADDR = '127.0.0.1:6379'; QDRANT_URL = 'http://127.0.0.1:6333'; QDRANT_API_KEY = ''
    QDRANT_COLLECTION = 'annexprime_records'; COOKIE_SECURE = 'false'
    SMTP_HOST = ''; SMTP_PORT = '587'; SMTP_USER = ''; SMTP_PASSWORD = ''; SMTP_FROM = ''; CARE_EMAIL = ''; ROOT_EMAIL = 'yashkorat17@gmail.com'
    UPLOAD_DIR = '../uploads'; BACKUP_DIR = 'data/backups'; LOG_DIR = 'data/logs'; DOWNLOAD_DIR = '../downloads'; PRINTER_APP_DIR = 'F:\Project\AnnexPrime Printing'
    STATIC_DIR = ''; TLS_CERT = ''; TLS_KEY = ''; TRUSTED_PROXIES = ''
    WSL_DISTRO = 'Ubuntu'; FRONTEND_PORT = '5173'; PROD_PORT = '443'; HOST_IP = ''
    MONGODB_WINDOWS_URI = 'mongodb://127.0.0.1:27017/?replicaSet=rs0&directConnection=true'
    MONGODB_DOCKER_URI = 'mongodb://127.0.0.1:27018/?replicaSet=rs0&directConnection=true'
    DOMAIN = ''; MONGO_PASSWORD = ''; MONGO_KEY = ''; MPIN_KEY = ''
    CLOUD_URL = ''; CLOUD_KEY = ''; CLOUD_DOMAIN = ''
}
# Settings that never stay blank: a new setup gets them like any missing one, and a .env that has the line with no
# value gets the default written into it. ROOT_EMAIL is the root account of every new application (backups).
$EnvRequired = @('ROOT_EMAIL')
# Secrets made once when missing, as random bytes in base64 or hex (hex where the value goes into an address);
# MONGO_KEY is a replica set key file, 1008 base64 characters; MPIN_KEY is the server key M-Pins are hashed under.
$EnvSecrets = @{ REDIS_PASSWORD = @(32, 'base64'); QDRANT_API_KEY = @(32, 'hex'); MONGO_PASSWORD = @(24, 'hex'); MONGO_KEY = @(756, 'base64'); MPIN_KEY = @(32, 'hex'); KAFKA_PASSWORD = @(32, 'hex'); CLOUD_KEY = @(32, 'hex') }
function New-Secret([int]$size, [string]$format) {
    $bytes = New-Object byte[] $size
    $rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
    try { $rng.GetBytes($bytes) } finally { $rng.Dispose() }
    if ($format -eq 'hex') { return -join ($bytes | ForEach-Object { $_.ToString('x2') }) }
    return [Convert]::ToBase64String($bytes)
}
# The project's one .env holds every setting. A missing key is added from backend/.env (older setups) or its
# default above, and missing secrets are made once (never printed). Values already set never change, except a
# required one ($EnvRequired) left blank, which takes its default in place.
function Sync-Env {
    $path = Join-Path $root '.env'
    $settings = Read-EnvFile $path
    $blank = @($EnvRequired | Where-Object { $settings.Contains($_) -and -not $settings[$_] })
    if ($blank) {
        $lines = [IO.File]::ReadAllLines($path)
        for ($i = 0; $i -lt $lines.Count; $i++) {
            foreach ($key in $blank) { if ($lines[$i] -match "^\s*$key\s*=\s*$") { $lines[$i] = "$key=$($EnvDefaults[$key])" } }
        }
        [IO.File]::WriteAllLines($path, $lines, (New-Object System.Text.UTF8Encoding $false))
        foreach ($key in $blank) { $settings[$key] = $EnvDefaults[$key] }
        Write-Host "Filled $($blank -join ', ') in .env"
    }
    $legacy = Read-EnvFile (Join-Path $root 'backend\.env')
    $added = @()
    foreach ($entry in $EnvDefaults.GetEnumerator()) {
        if ($settings.Contains($entry.Key)) { continue }
        $value = $entry.Value
        if ($legacy.Contains($entry.Key)) { $value = $legacy[$entry.Key] }
        if ($EnvSecrets.Contains($entry.Key) -and -not $value) { $size, $format = $EnvSecrets[$entry.Key]; $value = New-Secret $size $format }
        $settings[$entry.Key] = $value
        $added += "$($entry.Key)=$value"
    }
    if ($added) {
        $text = ''
        if ((Test-Path -LiteralPath $path) -and -not (Get-Content -LiteralPath $path -Raw).EndsWith("`n")) { $text = "`r`n" }
        # UTF-8 without a byte order mark, which Docker Compose would read as part of the first key.
        [IO.File]::AppendAllText($path, $text + ($added -join "`r`n") + "`r`n", (New-Object System.Text.UTF8Encoding $false))
        Write-Host "Added $($added.Count) setting(s) to .env"
    }
    return $settings
}

function Invoke-Docker([string]$command) {
    & wsl.exe -d $Distribution -- sh -c $command
    return $LASTEXITCODE -eq 0
}
# Starts a container that already exists; it never creates one.
function Start-Container([string]$name) {
    if (-not (Invoke-Docker "docker start $name >/dev/null")) { throw "Docker container $name was not found or Docker is not running in WSL ($Distribution). Create the project containers once from WSL with: docker compose up -d" }
    Write-Host "Started $name"
}
function Wait-Healthy([string]$name) {
    for ($i = 0; $i -lt 60; $i++) {
        $state = (& wsl.exe -d $Distribution -- docker inspect -f '{{if .State.Health}}{{.State.Health.Status}}{{else}}running{{end}}' $name).Trim()
        if ($state -eq 'healthy' -or $state -eq 'running') { return }
        Start-Sleep -Seconds 1
    }
    throw "$name did not become ready within a minute."
}
# Just after WSL wakes, Docker may not answer yet, which would read as a missing container.
function Wait-Docker {
    for ($i = 0; $i -lt 60; $i++) {
        if (Invoke-Docker 'docker info >/dev/null 2>&1') { return }
        Start-Sleep -Seconds 1
    }
    throw "Docker did not start in WSL ($Distribution) within a minute."
}
# Windows reaches the containers through WSL's port relay, which can lag behind a healthy container.
function Wait-Port([string]$address) {
    $hostName, $number = $address -split ':'
    $until = (Get-Date).AddMinutes(1)
    while ((Get-Date) -lt $until) {
        $client = New-Object Net.Sockets.TcpClient
        try { $client.Connect($hostName, [int]$number); return $true }
        catch { Start-Sleep -Seconds 1 }
        finally { $client.Close() }
    }
    return $false
}
function Find-Mongosh {
    $command = Get-Command mongosh -ErrorAction SilentlyContinue
    if ($command) { return $command.Source }
    # mongosh often sits a few folders above the server's bin folder.
    $path = (Get-CimInstance Win32_Service -Filter "Name='MongoDB'").PathName
    $dir = Split-Path -Parent ($path -replace '^"?([^"]*?mongod\.exe)"?.*$', '$1')
    while ($dir) {
        $candidate = Join-Path $dir 'mongosh.exe'
        if (Test-Path -LiteralPath $candidate) { return $candidate }
        $dir = Split-Path -Parent $dir
    }
    throw 'mongosh was not found. Install MongoDB Shell, or put mongosh on PATH.'
}
function Test-Admin { ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator) }

# The app needs MongoDB as a replica set (it uses transactions). The Windows service is turned into a
# single-node replica set once, with permission; other databases on it keep working as before.
function Start-WindowsMongo {
    $service = Get-Service MongoDB -ErrorAction SilentlyContinue
    if (-not $service) { throw 'The Windows MongoDB service is not installed. Choose the Docker container instead.' }
    if ($service.Status -ne 'Running') {
        if (-not (Test-Admin)) { throw 'The Windows MongoDB service is stopped. Start it from an administrator terminal (Start-Service MongoDB), or run this script as administrator.' }
        Start-Service MongoDB
    }
    $mongosh = Find-Mongosh
    $uri = 'mongodb://127.0.0.1:27017/?directConnection=true'
    $state = (& $mongosh --quiet $uri --eval 'try { print(rs.status().myState) } catch (e) { print(e.codeName) }' | Select-Object -Last 1)
    if ($state -eq 'NoReplicationEnabled') {
        $config = [regex]::Match((Get-CimInstance Win32_Service -Filter "Name='MongoDB'").PathName, '--config\s+"?([^"]+?)"?(\s|$)').Groups[1].Value
        Write-Host ''
        Write-Host 'The Windows MongoDB is not a replica set yet, and AnnexOne needs one for transactions.' -ForegroundColor Yellow
        Write-Host "This adds 'replication: replSetName: rs0' to $config (a copy is kept as .bak),"
        Write-Host 'restarts the MongoDB service and initiates the replica set. Other databases on it are not changed.'
        if (-not $config) { throw 'Could not find the MongoDB service configuration file.' }
        if (-not (Test-Admin)) { throw 'Run this script once in an administrator PowerShell to set this up, or choose the Docker container.' }
        if (-not (YesNo 'Set up the Windows MongoDB as a replica set now?' $false)) { throw 'Stopped. Choose the Docker container to run without changing the Windows MongoDB.' }
        Copy-Item -LiteralPath $config -Destination "$config.bak" -Force
        $text = Get-Content -LiteralPath $config -Raw
        if ($text -match '(?m)^#replication:\s*$') { $text = $text -replace '(?m)^#replication:\s*$', "replication:`r`n  replSetName: rs0" }
        else { $text = $text.TrimEnd() + "`r`n`r`nreplication:`r`n  replSetName: rs0`r`n" }
        Set-Content -LiteralPath $config -Value $text -Encoding ascii
        Restart-Service MongoDB
        Start-Sleep -Seconds 3
        $state = 'NotYetInitialized'
    }
    if ($state -eq 'NotYetInitialized') {
        & $mongosh --quiet $uri --eval "rs.initiate({_id:'rs0',members:[{_id:0,host:'127.0.0.1:27017'}]})" | Out-Null
        $state = ''
    }
    for ($i = 0; $i -lt 30 -and $state -ne '1'; $i++) {
        Start-Sleep -Seconds 1
        $state = (& $mongosh --quiet $uri --eval 'try { print(rs.status().myState) } catch (e) { print(e.codeName) }' | Select-Object -Last 1)
    }
    if ($state -ne '1') { throw "The Windows MongoDB replica set is not ready (state $state)." }
    Write-Host 'Windows MongoDB is running as replica set rs0 on 127.0.0.1:27017'
    # The first time, the app's data is still in the Docker container; offer to copy it across.
    $exists = (& $mongosh --quiet $uri --eval "print(db.getMongo().getDBNames().includes('annexprime'))" | Select-Object -Last 1)
    if ($exists -eq 'false' -and (YesNo 'Windows MongoDB has no AnnexOne data yet. Copy it from the Docker MongoDB container?' $true)) {
        Start-Container 'annexprime-mongo-1'
        Wait-Healthy 'annexprime-mongo-1'
        $copy = "const from = connect('mongodb://127.0.0.1:27018/annexprime?directConnection=true'); const to = db.getSiblingDB('annexprime');" +
            "for (const name of from.getCollectionNames()) { let batch = [], n = 0; from.getCollection(name).find().forEach(d => { batch.push(d); n++; if (batch.length === 500) { to.getCollection(name).insertMany(batch); batch = [] } });" +
            "if (batch.length) to.getCollection(name).insertMany(batch); print(name + ': ' + n) }"
        & $mongosh --quiet $uri --eval $copy
        if ($LASTEXITCODE -ne 0) { throw 'Copying the data failed.' }
    }
}

# Development works on its own database (DEV_MONGODB_DATABASE). The first time, it is filled with a copy of the
# business data (MONGODB_DATABASE, read only), leaving out its backups, whose files belong to production.
function Copy-DevDatabase([string]$uri, [string]$from, [string]$to) {
    if (-not $from) { $from = 'annexprime' }
    if (-not $to) { $to = 'annexprime_dev' }
    $mongosh = Find-Mongosh
    $state = (& $mongosh --quiet $uri --eval "const n = db.getMongo().getDBNames(); print(n.includes('$to') ? 'ready' : n.includes('$from') ? 'copy' : 'empty')" | Select-Object -Last 1)
    if ($state -ne 'copy') { return }
    if (-not (YesNo "Development uses its own database, $to. Copy the data from $from into it now? ($from is only read.)" $true)) { return }
    $copy = "const from = db.getSiblingDB('$from'); for (const n of from.getCollectionNames()) { if (n === 'backups') continue;" +
        " from.getCollection(n).aggregate([{ `$match: {} }, { `$out: { db: '$to', coll: n } }]).toArray(); print(n + ': ' + db.getSiblingDB('$to').getCollection(n).countDocuments()) }"
    & $mongosh --quiet $uri --eval $copy
    if ($LASTEXITCODE -ne 0) { throw 'Copying the data into the development database failed.' }
}

# The Wi-Fi/LAN address belongs to the adapter Windows uses for its default route; HOST_IP in .env overrides it.
function Get-HostIp([string]$preferred) {
    if ($preferred) { return $preferred }
    $route = Get-NetRoute -DestinationPrefix '0.0.0.0/0' -ErrorAction SilentlyContinue | Sort-Object { $_.RouteMetric + $_.InterfaceMetric } | Select-Object -First 1
    if ($route) { return (Get-NetIPAddress -InterfaceIndex $route.InterfaceIndex -AddressFamily IPv4 | Select-Object -First 1).IPAddress }
    return $null
}
# Browsers allow the camera only on HTTPS pages, so a self-signed certificate for this PC's addresses is made by
# scripts/dev-cert.go and kept in .local/https, reused until the IP changes or it is nearly a year old.
function Get-Certificate([string]$hostIp) {
    $cert = Join-Path $root ".local\https\$hostIp.pem"
    $key = Join-Path $root ".local\https\$hostIp-key.pem"
    if (-not (Test-Path -LiteralPath $key) -or (Get-Item -LiteralPath $cert -ErrorAction SilentlyContinue).LastWriteTime -lt (Get-Date).AddDays(-330)) {
        Push-Location $root
        try { & go run scripts/dev-cert.go -cert $cert -key $key localhost 127.0.0.1 $hostIp } finally { Pop-Location }
        if ($LASTEXITCODE -ne 0) { throw 'Could not create the HTTPS certificate.' }
    }
    return @{ Cert = $cert; Key = $key }
}

# A running API serves frontend\dist straight from disk, so a build while it runs hands its pages a frontend newer
# than its own code (lists then fail to load: every refresh and company switch ends on the sign-in page), and the
# new API cannot take the port anyway and exits. So an AnnexOne already on the port stops first, after asking;
# anything else there is an error.
function Stop-RunningApi([int]$Port, [bool]$MemorySessions) {
    $listener = Get-NetTCPConnection -State Listen -LocalPort $Port -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $listener) { return }
    $old = Get-Process -Id $listener.OwningProcess -ErrorAction SilentlyContinue
    if (-not $old -or $old.ProcessName -ne 'annexprime') {
        $name = 'another program'
        if ($old) { $name = $old.ProcessName }
        throw "Port $Port is in use by $name (process $($listener.OwningProcess)). Stop it, or set PROD_PORT in .env."
    }
    $since = 'earlier'
    if ($old.StartTime) { $since = 'since ' + $old.StartTime.ToString('d MMM yyyy HH:mm') }
    if ((Ask "AnnexOne is already running on port $Port ($since, process $($old.Id)). It has to stop before a build or a new start." @('Stop it, then continue', 'Leave it running and stop here') 0) -ne 0) {
        throw 'AnnexOne is still running; nothing was built or started.'
    }
    try { Stop-Process -Id $old.Id -Force -ErrorAction Stop }
    catch { throw "Could not stop process $($old.Id): it was started as administrator. Close its window, or in an administrator PowerShell run: Stop-Process -Id $($old.Id) -Force" }
    Wait-Process -Id $old.Id -Timeout 15 -ErrorAction SilentlyContinue
    if ($MemorySessions) { Write-Host 'Stopped it. Its sessions lived in its memory (USE_REDIS is off), so everyone signs in again.' -ForegroundColor Yellow }
    else { Write-Host 'Stopped it.' }
}

# Production on this PC: the API serves the built app and its data over HTTPS on PROD_PORT, to this PC and to
# phones and PCs on the Wi-Fi. MongoDB is the Windows service or the WSL container ($Mongo 'Windows' or 'Docker');
# Redis and Qdrant are the existing WSL containers, started only with USE_REDIS / USE_QDRANT=yes in .env (otherwise
# the API keeps sessions in memory and searches MongoDB). With the Windows MongoDB and both off, WSL is not used.
function Start-Production([string]$Mongo, [switch]$NoBuild) {
    $settings = Sync-Env
    if (-not $settings.SMTP_HOST -or -not ($settings.SMTP_FROM -or $settings.SMTP_USER)) {
        throw "Production emails sign-up and password-reset codes. Fill SMTP_HOST, SMTP_PORT, SMTP_USER, SMTP_PASSWORD and SMTP_FROM in $(Join-Path $root '.env') (for Gmail, an app password), then run this again."
    }
    $port = 443
    if ($settings.PROD_PORT) { $port = [int]$settings.PROD_PORT }
    Stop-RunningApi $port ($settings.USE_REDIS -notin 'yes', 'true')

    # Asked first, so the rest runs unattended. -NoBuild answers no; with no build yet, it always builds.
    $exe = Join-Path $root 'backend\bin\annexprime.exe'
    $dist = Join-Path $root 'frontend\dist'
    $build = -not ((Test-Path -LiteralPath $exe) -and (Test-Path -LiteralPath (Join-Path $dist 'index.html')))
    if (-not $build -and -not $NoBuild) {
        $built = (Get-Item -LiteralPath $exe).LastWriteTime.ToString('d MMM yyyy HH:mm')
        $build = (Ask 'Build the app first?' @('Yes, build, then run', "No, run the last build ($built)") 0) -eq 0
    }

    $api = $null
    $keepAlive = $null
    $redis = $settings.USE_REDIS -in 'yes', 'true'
    $qdrant = $settings.USE_QDRANT -in 'yes', 'true'
    try {
        # Docker in WSL stops when WSL goes idle, and a build takes longer than that, so a sleeping WSL process
        # keeps it running from the first step.
        if ($Mongo -ne 'Windows' -or $redis -or $qdrant) {
            $keepAlive = Start-Process wsl.exe -ArgumentList '-d', $Distribution, '--', 'sleep', 'infinity' -WindowStyle Hidden -PassThru
            Wait-Docker
        }
        if ($Mongo -eq 'Windows') { Start-WindowsMongo; $mongoUri = $settings.MONGODB_WINDOWS_URI }
        else { Start-Container 'annexprime-mongo-1'; Wait-Healthy 'annexprime-mongo-1'; $mongoUri = $settings.MONGODB_DOCKER_URI }
        if ($redis) { Start-Container 'annexprime-redis-1'; Wait-Healthy 'annexprime-redis-1' }
        if ($qdrant) {
            $qdrant = Invoke-Docker 'docker start qdrant >/dev/null 2>&1'
            if ($qdrant) { Write-Host 'Started qdrant' }
            else { Write-Host 'Qdrant container not found; search falls back to MongoDB.' -ForegroundColor Yellow }
        }

        if ($build) {
            Write-Host 'Building the frontend and the API...'
            Push-Location (Join-Path $root 'frontend')
            try { & npm.cmd run build; if ($LASTEXITCODE -ne 0) { throw 'The frontend build failed.' } } finally { Pop-Location }
            Push-Location (Join-Path $root 'backend')
            try { & go build -trimpath -ldflags '-s -w' -o bin\annexprime.exe ./cmd/server; if ($LASTEXITCODE -ne 0) { throw 'The API build failed.' } } finally { Pop-Location }
        }

        $hostIp = Get-HostIp $settings.HOST_IP
        if (-not $hostIp) { throw 'Could not find this PC''s network address. Set HOST_IP in .env.' }
        $tls = Get-Certificate $hostIp
        # Browsers leave the default HTTPS port out of the address and its Origin.
        $suffix = ''
        if ($port -ne 443) { $suffix = ":$port" }
        $env:APP_ENV = 'production'
        $env:COOKIE_SECURE = 'true'
        $env:API_ADDR = "0.0.0.0:$port"
        $env:STATIC_DIR = $dist
        $env:TLS_CERT = $tls.Cert
        $env:TLS_KEY = $tls.Key
        $env:MONGODB_URI = $mongoUri
        $env:APP_ORIGIN = "https://localhost$suffix,https://$hostIp$suffix"

        # The API stops at once without MongoDB and Redis, and it fills the Qdrant search index only when it starts.
        $addresses = @(([Uri]$mongoUri).Authority)
        if ($redis) { $addresses += $settings.REDIS_ADDR }
        foreach ($address in $addresses) {
            if (-not (Wait-Port $address)) { throw "The database on $address did not answer within a minute." }
        }
        if ($qdrant -and -not (Wait-Port ([Uri]$settings.QDRANT_URL).Authority)) { Write-Host 'Qdrant did not answer within a minute; search falls back to MongoDB.' -ForegroundColor Yellow }
        $api = Start-Process $exe -WorkingDirectory (Join-Path $root 'backend') -NoNewWindow -PassThru
        Write-Host ''
        Write-Host "  On this PC:                       https://localhost$suffix"
        Write-Host "  Phones and PCs on the Wi-Fi:      https://$hostIp$suffix"
        Write-Host 'Each browser warns about the self-signed certificate the first time: choose Advanced, then continue.'
        Write-Host 'If other devices cannot connect, allow annexprime.exe through Windows Firewall on Private networks, or run once as administrator:'
        Write-Host "  New-NetFirewallRule -DisplayName 'AnnexOne $port' -Direction Inbound -Protocol TCP -LocalPort $port -Action Allow -Profile Private"
        Write-Host 'Press Ctrl+C to stop.'
        Wait-Process -Id $api.Id
    }
    finally {
        foreach ($process in @($api, $keepAlive)) {
            # A child that already exited makes taskkill print an error; it is harmless, so cmd hides it.
            if ($process -and -not $process.HasExited) { & cmd.exe /c "taskkill /PID $($process.Id) /T /F >nul 2>&1" }
        }
        Remove-Item Env:APP_ENV, Env:COOKIE_SECURE, Env:API_ADDR, Env:STATIC_DIR, Env:TLS_CERT, Env:TLS_KEY, Env:MONGODB_URI, Env:APP_ORIGIN -ErrorAction SilentlyContinue
    }
}
