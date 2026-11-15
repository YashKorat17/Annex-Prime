# AnnexPrime production on this PC, running hidden in the background and managed like docker compose:
#   .\scripts\Production.ps1 up            start the newest release (builds the first one when there is none)
#   .\scripts\Production.ps1 up -Build     build a release from this folder's code, then switch production to it
#   .\scripts\Production.ps1 status        running or not, release, health, addresses, newer code waiting (also: ps)
#   .\scripts\Production.ps1 logs -f       the API's log; -f keeps printing new lines, -n 300 shows more
#   .\scripts\Production.ps1 stop | start | restart | down
#   .\scripts\Production.ps1 build | releases | rollback | pull | update | config | help
# A release is the frontend and the API built together from one commit, kept in .local\production\releases. Building
# one never touches the running API, which serves its own release's pages, so pages and API always match; up switches.
# The databases, .env, uploads and backups are the same as Production-WindowsMongo.ps1 uses.
[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [ValidateSet('up', 'start', 'stop', 'restart', 'down', 'status', 'ps', 'logs', 'build', 'releases', 'rollback', 'pull', 'update', 'config', 'help')]
    [string]$Command = 'help',
    # up, restart: build a new release from this folder's code first, then switch production to it.
    [switch]$Build,
    # up: run this release (a name from the releases command) instead of the newest.
    [string]$Release,
    # up, start, restart: MongoDB as the Windows service (the default) or the Docker container in WSL; it is remembered.
    [ValidateSet('Windows', 'Docker')]
    [string]$Mongo,
    # logs: keep printing new lines until Ctrl+C.
    [Alias('f')]
    [switch]$Follow,
    # logs: how many of the last lines to show.
    [Alias('n')]
    [ValidateRange(1, 100000)]
    [int]$Tail = 100,
    # build, up -Build, update: how many releases to keep; the one production runs always stays.
    [ValidateRange(1, 20)]
    [int]$Keep = 3,
    # up always runs in the background; -d is accepted out of docker habit (it would otherwise read as -Debug).
    [Alias('d')]
    [switch]$Detach
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\Common.ps1"
$Distribution = (Read-EnvFile (Join-Path $root '.env')).WSL_DISTRO
if (-not $Distribution) { $Distribution = 'Ubuntu' }

$production = Join-Path $root '.local\production'
$releasesDir = Join-Path $production 'releases'
$logsDir = Join-Path $production 'logs'
# What up started: process, release, MongoDB choice, log. Read by every other command.
$stateFile = Join-Path $production 'state.json'
# The API always runs from this one copy of its release's exe, so Windows Firewall sees one program across releases.
$runExe = Join-Path $production 'annexprime.exe'
$utf8 = New-Object System.Text.UTF8Encoding $false

# ---- Settings and state ----

# .env with the defaults filled in, only read (up and build add missing keys to .env, as the other scripts do).
function Read-Settings {
    $settings = Read-EnvFile (Join-Path $root '.env')
    foreach ($entry in $EnvDefaults.GetEnumerator()) {
        if (-not $settings.Contains($entry.Key)) { $settings[$entry.Key] = $entry.Value }
    }
    return $settings
}
function Get-Port($settings) {
    if ($settings.PROD_PORT) { return [int]$settings.PROD_PORT }
    return 443
}
function Read-State {
    if (-not (Test-Path -LiteralPath $stateFile)) { return $null }
    try { return (Get-Content -LiteralPath $stateFile -Raw | ConvertFrom-Json) } catch { return $null }
}
function Save-State($state) {
    New-Item -ItemType Directory -Force -Path $production | Out-Null
    [IO.File]::WriteAllText($stateFile, ($state | ConvertTo-Json), $utf8)
}
# Sets a field of the state as read back, adding it when an older state lacks it.
function Set-StateField($state, [string]$Name, $Value) { $state | Add-Member -NotePropertyName $Name -NotePropertyValue $Value -Force }

# git's answer as one trimmed string, or $null when git is missing or fails.
function Invoke-Git([string[]]$GitArgs) {
    $ErrorActionPreference = 'Continue'
    try { $out = & git -C $root @GitArgs 2>$null } catch { return $null }
    if ($LASTEXITCODE -ne 0) { return $null }
    return (@($out) -join "`n").Trim()
}
# Runs a build tool, showing its output; its exit code decides. Some hosts would otherwise stop Windows PowerShell
# at the first warning a tool writes to stderr.
function Invoke-Native([scriptblock]$Call, [string]$Failure) {
    $ErrorActionPreference = 'Continue'
    $global:LASTEXITCODE = 0
    & $Call | Out-Host
    if ($LASTEXITCODE -ne 0) { throw $Failure }
}
function Write-Row([string]$Label, [string]$Text, [ConsoleColor]$Color = 'Gray') { Write-Host ('  {0,-10} {1}' -f $Label, $Text) -ForegroundColor $Color }
function Format-Age([TimeSpan]$Span) {
    if ($Span.TotalDays -ge 1) { return '{0} d {1} h' -f [math]::Floor($Span.TotalDays), $Span.Hours }
    if ($Span.TotalHours -ge 1) { return '{0} h {1} min' -f [math]::Floor($Span.TotalHours), $Span.Minutes }
    return '{0} min' -f [math]::Floor($Span.TotalMinutes)
}
function Hide-Password([string]$Uri) { return $Uri -replace '://[^/@]+@', '://***@' }
# A folder setting: relative to backend\, where the API runs, unless it is a full path.
function Resolve-ApiPath([string]$Path) {
    if (-not $Path) { return '(not set)' }
    if ([IO.Path]::IsPathRooted($Path)) { return $Path }
    return [IO.Path]::GetFullPath((Join-Path (Join-Path $root 'backend') $Path))
}
function Show-LogTail([string]$Log, [int]$Lines) {
    if ($Log -and (Test-Path -LiteralPath $Log)) { Get-Content -LiteralPath $Log -Tail $Lines -Encoding UTF8 | ForEach-Object { Write-Host "    $_" } }
}

# ---- Releases ----

# Release names, newest first: the folders holding a finished build.
function Get-Releases {
    if (-not (Test-Path -LiteralPath $releasesDir)) { return @() }
    return @(Get-ChildItem -LiteralPath $releasesDir -Directory | Where-Object { $_.Name -notlike '*.part' -and (Test-Path -LiteralPath (Join-Path $_.FullName 'annexprime.exe')) } | Sort-Object Name -Descending | ForEach-Object { $_.Name })
}
function Get-ReleaseInfo([string]$Name) {
    if (-not $Name) { return $null }
    $file = Join-Path $releasesDir "$Name\release.json"
    if (-not (Test-Path -LiteralPath $file)) { return $null }
    try { return (Get-Content -LiteralPath $file -Raw | ConvertFrom-Json) } catch { return $null }
}
# The release that ran last, when it is still on disk.
function Get-LastRelease($state) {
    if ($state -and $state.Release -and (Test-Path -LiteralPath (Join-Path $releasesDir "$($state.Release)\annexprime.exe"))) { return [string]$state.Release }
    return ''
}

# Builds the frontend and the API together into a new release folder. It is built as <name>.part and renamed only
# when both are done, so a failed build leaves no half release; the running API is never touched.
function Build-Release {
    foreach ($tool in 'node', 'go') {
        if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { throw "$tool is not on PATH, so the app cannot be built." }
    }
    $commit = Invoke-Git @('rev-parse', '--short', 'HEAD')
    $name = Get-Date -Format 'yyyyMMdd-HHmmss'
    if ($commit) { $name += "-$commit" }
    $work = Join-Path $releasesDir "$name.part"
    New-Item -ItemType Directory -Force -Path $work | Out-Null
    $done = $false
    try {
        $frontend = Join-Path $root 'frontend'
        $dist = Join-Path $work 'dist'
        Push-Location $frontend
        try {
            # A pull that brought new packages changes package-lock.json; they are installed before building.
            $installed = Join-Path $frontend 'node_modules\.package-lock.json'
            if (-not (Test-Path -LiteralPath $installed) -or (Get-Item -LiteralPath (Join-Path $frontend 'package-lock.json')).LastWriteTime -gt (Get-Item -LiteralPath $installed).LastWriteTime) {
                Write-Host 'Installing the frontend packages (package-lock.json changed)...'
                Invoke-Native { & npm.cmd ci --no-audit --no-fund } 'Installing the frontend packages failed.'
            }
            Write-Host 'Building the frontend...'
            Invoke-Native { & node (Join-Path $frontend 'node_modules\vite\bin\vite.js') build --outDir $dist --emptyOutDir } 'The frontend build failed.'
        }
        finally { Pop-Location }
        if (-not (Test-Path -LiteralPath (Join-Path $dist 'index.html'))) { throw 'The frontend build left no index.html.' }
        $exe = Join-Path $work 'annexprime.exe'
        Push-Location (Join-Path $root 'backend')
        try {
            Write-Host 'Building the API...'
            Invoke-Native { & go build -trimpath -ldflags '-s -w' -o $exe ./cmd/server } 'The API build failed.'
        }
        finally { Pop-Location }
        if (-not (Test-Path -LiteralPath $exe)) { throw 'The API build left no annexprime.exe.' }
        $info = [ordered]@{ name = $name; commit = $commit; branch = (Invoke-Git @('rev-parse', '--abbrev-ref', 'HEAD')); changes = [bool](Invoke-Git @('status', '--porcelain', '--untracked-files=no')); builtAt = (Get-Date).ToString('o') }
        [IO.File]::WriteAllText((Join-Path $work 'release.json'), ($info | ConvertTo-Json), $utf8)
        Rename-Item -LiteralPath $work -NewName $name
        $done = $true
    }
    finally {
        if (-not $done) { Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue }
    }
    Write-Host "Built release $name" -ForegroundColor Green
    Remove-OldReleases
    return $name
}
# Keeps the newest $Keep releases and the one that ran last; deletes the others and builds that never finished.
function Remove-OldReleases {
    $last = Get-LastRelease (Read-State)
    $all = @(Get-Releases)
    for ($i = $Keep; $i -lt $all.Count; $i++) {
        if ($all[$i] -eq $last) { continue }
        Remove-Item -LiteralPath (Join-Path $releasesDir $all[$i]) -Recurse -Force -ErrorAction SilentlyContinue
        Write-Host "Removed old release $($all[$i])"
    }
    Get-ChildItem -LiteralPath $releasesDir -Directory -Filter '*.part' -ErrorAction SilentlyContinue | Where-Object { $_.LastWriteTime -lt (Get-Date).AddDays(-1) } | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
}
# The newest 30 runs keep their logs.
function Remove-OldLogs {
    Get-ChildItem -LiteralPath $logsDir -Filter '*.log' -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -notlike '*.out.log' } | Sort-Object Name -Descending | Select-Object -Skip 30 | ForEach-Object {
        Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue
        Remove-Item -LiteralPath ($_.FullName -replace '\.log$', '.out.log') -Force -ErrorAction SilentlyContinue
    }
}

# ---- The running API ----

# What listens on the port, if anything.
function Get-PortOwner([int]$Port) {
    $listener = Get-NetTCPConnection -State Listen -LocalPort $Port -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $listener) { return $null }
    $process = Get-Process -Id $listener.OwningProcess -ErrorAction SilentlyContinue
    if ($process) { return $process }
    return [pscustomobject]@{ Id = $listener.OwningProcess; ProcessName = 'an unknown program' }
}
# The AnnexPrime API processes: the one listening on the port, however it was started, and the one up started, which
# may still be starting. A process number can be reused, so the state's counts only with the start time it recorded.
function Find-Api([int]$Port, $state) {
    $found = [ordered]@{}
    $owner = Get-PortOwner $Port
    if ($owner -and $owner.ProcessName -eq 'annexprime') { $found[[string]$owner.Id] = $owner }
    if ($state -and $state.Pid -and -not $state.Stopped) {
        $p = Get-Process -Id $state.Pid -ErrorAction SilentlyContinue
        if ($p -and $p.ProcessName -eq 'annexprime' -and $p.StartTime -and [math]::Abs(($p.StartTime - [datetime]$state.Started).TotalSeconds) -lt 5) { $found[[string]$p.Id] = $p }
    }
    return @($found.Values)
}
# The process up started, when it is running.
function Get-OwnApi($running, $state) {
    if (-not $state -or $state.Stopped) { return $null }
    return $running | Where-Object { $_.Id -eq $state.Pid } | Select-Object -First 1
}

# Ctrl+C lets the API finish its requests and close its connections (main.go). It reaches a program only from inside
# that program's console, so a short-lived hidden PowerShell attaches to the API's console and sends it, ignoring it
# itself, and only when the API is alone there: an API started in someone's terminal shares it with that terminal.
function Send-CtrlC([int]$Id) {
    $helperScript = @'
$signature = @"
[DllImport("kernel32.dll")] public static extern bool FreeConsole();
[DllImport("kernel32.dll")] public static extern bool AttachConsole(uint processId);
[DllImport("kernel32.dll")] public static extern uint GetConsoleProcessList(uint[] processIds, uint count);
[DllImport("kernel32.dll")] public static extern bool SetConsoleCtrlHandler(System.IntPtr handler, bool add);
[DllImport("kernel32.dll")] public static extern bool GenerateConsoleCtrlEvent(uint ctrlEvent, uint processGroupId);
"@
Add-Type -Name Ctrl -Namespace AnnexPrimeStop -MemberDefinition $signature
[void][AnnexPrimeStop.Ctrl]::FreeConsole()
if (-not [AnnexPrimeStop.Ctrl]::AttachConsole(API_PROCESS_ID)) { exit 1 }
$ids = New-Object 'uint32[]' 8
if ([AnnexPrimeStop.Ctrl]::GetConsoleProcessList($ids, 8) -ne 2) { exit 2 }
[void][AnnexPrimeStop.Ctrl]::SetConsoleCtrlHandler([IntPtr]::Zero, $true)
if (-not [AnnexPrimeStop.Ctrl]::GenerateConsoleCtrlEvent(0, 0)) { exit 3 }
exit 0
'@
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($helperScript.Replace('API_PROCESS_ID', [string]$Id)))
    try {
        $helper = Start-Process powershell.exe -ArgumentList "-NoProfile -NonInteractive -EncodedCommand $encoded" -WindowStyle Hidden -PassThru
        $null = $helper.Handle
        if (-not $helper.WaitForExit(20000)) { return $false }
        # 0xC000013A: the helper was ended by the Ctrl+C it had just sent.
        return ($helper.ExitCode -eq 0 -or $helper.ExitCode -eq -1073741510)
    }
    catch { return $false }
}
# Stops API processes: Ctrl+C first, then forcefully when one is still running 30 seconds later.
function Stop-Api([object[]]$Processes) {
    foreach ($p in $Processes) {
        # Holding the process open keeps its number from passing to another program before this is done.
        try { $null = $p.Handle }
        catch {
            if (-not (Get-Process -Id $p.Id -ErrorAction SilentlyContinue)) { continue }
            throw "Could not stop process $($p.Id): it runs as administrator. Stop it in an administrator PowerShell: Stop-Process -Id $($p.Id) -Force"
        }
        Write-Host "Stopping AnnexPrime (process $($p.Id))..."
        if ((Send-CtrlC $p.Id) -and $p.WaitForExit(30000)) { continue }
        if (-not $p.HasExited) {
            Write-Host 'Ending it now.' -ForegroundColor Yellow
            try { $p.Kill() } catch { }
            $null = $p.WaitForExit(10000)
        }
        if (-not $p.HasExited) { throw "Process $($p.Id) did not stop." }
    }
}
# The sleeping WSL process that kept Docker awake for this run.
function Stop-KeepAlive($state) {
    if (-not $state -or -not $state.KeepAlive) { return }
    $p = Get-Process -Id $state.KeepAlive -ErrorAction SilentlyContinue
    if ($p -and $p.ProcessName -eq 'wsl') { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
}
# What /api/status says, as JSON (a browser opening it gets the HTML page). The certificate is this PC's own
# self-signed one, so only this call skips checking it.
function Test-Health([int]$Port) {
    $ProgressPreference = 'SilentlyContinue'
    $uri = "https://127.0.0.1:$Port/api/status"
    $headers = @{ Accept = 'application/json' }
    try {
        if ($PSVersionTable.PSVersion.Major -ge 6) {
            $reply = Invoke-RestMethod -Uri $uri -Headers $headers -TimeoutSec 5 -SkipCertificateCheck
        }
        else {
            $protocol = [Net.ServicePointManager]::SecurityProtocol
            [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
            [Net.ServicePointManager]::ServerCertificateValidationCallback = { $true }
            try { $reply = Invoke-RestMethod -Uri $uri -Headers $headers -TimeoutSec 5 }
            finally {
                [Net.ServicePointManager]::ServerCertificateValidationCallback = $null
                [Net.ServicePointManager]::SecurityProtocol = $protocol
            }
        }
        $load = ''
        if ($reply.computer -and $reply.computer.cpuPercent -ge 0) { $load = " (CPU $($reply.computer.cpuPercent)%)" }
        return "ok: $($reply.message)$load"
    }
    catch {
        $detail = $_.Exception.Message
        if ($_.ErrorDetails -and $_.ErrorDetails.Message) {
            # A 503 carries the whole report; its error says which service is down.
            $detail = $_.ErrorDetails.Message
            try { $down = $detail | ConvertFrom-Json; if ($down.error) { $detail = $down.error } } catch { }
        }
        return "failing: $detail"
    }
}
# Whether Windows Firewall lets other devices reach the port: a rule for the port, or one for the API's program.
function Test-Firewall([int]$Port) {
    try {
        $rules = @(Get-NetFirewallPortFilter -Protocol TCP -ErrorAction Stop | Where-Object { @($_.LocalPort) -contains [string]$Port } | Get-NetFirewallRule -ErrorAction Stop)
        $rules += @(Get-NetFirewallApplicationFilter -Program $runExe -ErrorAction SilentlyContinue | Get-NetFirewallRule -ErrorAction SilentlyContinue)
        return [bool]($rules | Where-Object { $_.Enabled -eq 'True' -and $_.Direction -eq 'Inbound' -and $_.Action -eq 'Allow' })
    }
    catch { return $true }
}

# Starts a release in the background: its databases, then the API in a hidden window of its own with its log in a file,
# so it keeps running after this window closes; then waits until it answers.
function Start-Api([string]$Name, [string]$Db) {
    $settings = Sync-Env
    if (-not $settings.SMTP_HOST -or -not ($settings.SMTP_FROM -or $settings.SMTP_USER)) {
        throw "Production emails sign-up and password-reset codes. Fill SMTP_HOST, SMTP_PORT, SMTP_USER, SMTP_PASSWORD and SMTP_FROM in $(Join-Path $root '.env') (for Gmail, an app password), then run this again."
    }
    $port = Get-Port $settings
    $owner = Get-PortOwner $port
    if ($owner) { throw "Port $port is in use by $($owner.ProcessName) (process $($owner.Id)). Stop it, or set PROD_PORT in .env." }
    $dir = Join-Path $releasesDir $Name
    $redis = $settings.USE_REDIS -in 'yes', 'true'
    $qdrant = $settings.USE_QDRANT -in 'yes', 'true'
    $keepAlive = $null
    try {
        if ($Db -ne 'Windows' -or $redis -or $qdrant) {
            # Docker in WSL stops when WSL goes idle: a sleeping WSL process keeps it up while production runs.
            $keepAlive = Start-Process wsl.exe -ArgumentList '-d', $Distribution, '--', 'sleep', 'infinity' -WindowStyle Hidden -PassThru
            Wait-Docker
        }
        if ($Db -eq 'Windows') { Start-WindowsMongo; $mongoUri = $settings.MONGODB_WINDOWS_URI }
        else { Start-Container 'annexprime-mongo-1'; Wait-Healthy 'annexprime-mongo-1'; $mongoUri = $settings.MONGODB_DOCKER_URI }
        if ($redis) { Start-Container 'annexprime-redis-1'; Wait-Healthy 'annexprime-redis-1' }
        if ($qdrant) {
            if (Invoke-Docker 'docker start qdrant >/dev/null 2>&1') { Write-Host 'Started qdrant' }
            else { Write-Host 'Qdrant container not found; search falls back to MongoDB.' -ForegroundColor Yellow }
        }
        $addresses = @(([Uri]$mongoUri).Authority)
        if ($redis) { $addresses += $settings.REDIS_ADDR }
        foreach ($address in $addresses) {
            if (-not (Wait-Port $address)) { throw "The database on $address did not answer within a minute." }
        }
        $hostIp = Get-HostIp $settings.HOST_IP
        if (-not $hostIp) { throw 'Could not find this PC''s network address. Set HOST_IP in .env.' }
        $tls = Get-Certificate $hostIp | Select-Object -Last 1
        New-Item -ItemType Directory -Force -Path $logsDir | Out-Null
        try { Copy-Item -LiteralPath (Join-Path $dir 'annexprime.exe') -Destination $runExe -Force }
        catch { throw "Could not replace $runExe; a program is still running it. Stop it, then run this again." }
        $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
        $log = Join-Path $logsDir "$stamp.log"
        $suffix = ''
        if ($port -ne 443) { $suffix = ":$port" }
        # The API takes these from its environment before .env; this window's own values come back afterwards.
        $vars = [ordered]@{ APP_ENV = 'production'; COOKIE_SECURE = 'true'; API_ADDR = "0.0.0.0:$port"; STATIC_DIR = (Join-Path $dir 'dist'); TLS_CERT = $tls.Cert; TLS_KEY = $tls.Key; MONGODB_URI = $mongoUri; APP_ORIGIN = "https://localhost$suffix,https://$hostIp$suffix" }
        $saved = @{}
        foreach ($key in $vars.Keys) {
            $saved[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
            [Environment]::SetEnvironmentVariable($key, $vars[$key], 'Process')
        }
        try {
            # Go writes its log to stderr; stdout goes to a file too, so the API holds nothing of this window open.
            $api = Start-Process -FilePath $runExe -WorkingDirectory (Join-Path $root 'backend') -WindowStyle Hidden -RedirectStandardError $log -RedirectStandardOutput (Join-Path $logsDir "$stamp.out.log") -PassThru
        }
        finally {
            foreach ($key in $vars.Keys) { [Environment]::SetEnvironmentVariable($key, $saved[$key], 'Process') }
        }
        $null = $api.Handle
        $keepId = 0
        if ($keepAlive) { $keepId = $keepAlive.Id }
        Save-State ([ordered]@{ Pid = $api.Id; Started = $api.StartTime.ToString('o'); Port = $port; Release = $Name; Mongo = $Db; Log = $log; KeepAlive = $keepId; Stopped = $false; StoppedAt = '' })
    }
    catch {
        if ($keepAlive -and -not $keepAlive.HasExited) { Stop-Process -Id $keepAlive.Id -Force -ErrorAction SilentlyContinue }
        throw
    }
    Write-Host "Starting release $Name (process $($api.Id))" -NoNewline
    # A first start on a large database builds its unique indexes before it listens.
    $until = (Get-Date).AddMinutes(3)
    $listening = $false
    while (-not $api.HasExited -and (Get-Date) -lt $until) {
        if (Get-NetTCPConnection -State Listen -LocalPort $port -OwningProcess $api.Id -ErrorAction SilentlyContinue) { $listening = $true; break }
        Write-Host '.' -NoNewline
        Start-Sleep -Seconds 1
    }
    Write-Host ''
    if ($api.HasExited) {
        Stop-KeepAlive (Read-State)
        Write-Host "It stopped while starting (exit code $($api.ExitCode)). The end of its log:" -ForegroundColor Red
        Show-LogTail $log 25
        throw "AnnexPrime did not start. Its whole log: $log"
    }
    Remove-OldLogs
    if (-not $listening) {
        Write-Host 'It is still starting after 3 minutes. Check again with: .\scripts\Production.ps1 status' -ForegroundColor Yellow
        return
    }
    Write-Host "AnnexPrime is running release $Name." -ForegroundColor Green
    Write-Row 'Health' (Test-Health $port)
    Write-Row 'Status page' "https://localhost$suffix/api/status"
    Write-Row 'This PC' "https://localhost$suffix"
    Write-Row 'Wi-Fi' "https://$hostIp$suffix  (phones and PCs on this network)"
    Write-Row 'Log' '.\scripts\Production.ps1 logs -f'
    if (-not $redis) { Write-Host '  Sessions live in the API''s memory (USE_REDIS=no): after a restart everyone signs in again.' -ForegroundColor DarkGray }
    if (-not (Test-Firewall $port)) {
        Write-Host "  Other devices cannot reach port $port until Windows Firewall allows it. Once, in an administrator PowerShell:" -ForegroundColor Yellow
        Write-Host "    New-NetFirewallRule -DisplayName 'AnnexPrime $port' -Direction Inbound -Protocol TCP -LocalPort $port -Action Allow -Profile Private"
    }
}

# ---- Commands ----

# up: production on the wanted release (the newest by default), building one when asked or when there is none.
# Already running it with the same MongoDB: nothing to do. Running anything else: stopped first.
function Invoke-Up([string]$Wanted, [switch]$Fresh, [string]$Db) {
    if ($Fresh) { $Wanted = Build-Release }
    elseif (-not $Wanted) {
        $Wanted = @(Get-Releases) | Select-Object -First 1
        if (-not $Wanted) {
            Write-Host 'No release is built yet; building the first one.'
            $Wanted = Build-Release
        }
    }
    if (-not (Test-Path -LiteralPath (Join-Path $releasesDir "$Wanted\annexprime.exe"))) { throw "There is no release $Wanted. List them with: .\scripts\Production.ps1 releases" }
    $port = Get-Port (Read-Settings)
    $state = Read-State
    if (-not $Db) {
        $Db = 'Windows'
        if ($state -and $state.Mongo) { $Db = [string]$state.Mongo }
    }
    $running = @(Find-Api $port $state)
    if ((Get-OwnApi $running $state) -and $state.Release -eq $Wanted -and $state.Mongo -eq $Db) {
        Write-Host "AnnexPrime is already running release $Wanted (process $($state.Pid))." -ForegroundColor Green
        return
    }
    if ($running.Count) {
        Stop-Api $running
        Stop-KeepAlive $state
    }
    Start-Api $Wanted $Db
}
# start: the release that ran last, when production is stopped.
function Invoke-Start {
    $state = Read-State
    $running = @(Find-Api (Get-Port (Read-Settings)) $state)
    if ($running.Count) {
        Write-Host "AnnexPrime is already running (process $($running[0].Id))." -ForegroundColor Green
        return
    }
    Invoke-Up -Wanted (Get-LastRelease $state) -Db $Mongo
}
function Invoke-Stop {
    $settings = Read-Settings
    $state = Read-State
    $running = @(Find-Api (Get-Port $settings) $state)
    if ($running.Count) {
        Stop-Api $running
        Write-Host 'AnnexPrime stopped.' -ForegroundColor Green
        if ($settings.USE_REDIS -notin 'yes', 'true') { Write-Host 'Its sessions lived in its memory, so everyone signs in again after the next start.' -ForegroundColor DarkGray }
    }
    else { Write-Host 'AnnexPrime is not running.' }
    Stop-KeepAlive $state
    if ($state -and -not $state.Stopped) {
        Set-StateField $state 'Stopped' $true
        Set-StateField $state 'StoppedAt' ((Get-Date).ToString('o'))
        Set-StateField $state 'KeepAlive' 0
        Save-State $state
    }
}
function Invoke-Restart {
    if ($Build) {
        Invoke-Up -Fresh -Db $Mongo
        return
    }
    $last = Get-LastRelease (Read-State)
    Invoke-Stop
    Invoke-Up -Wanted $last -Db $Mongo
}
function Invoke-Down {
    Invoke-Stop
    if (Test-Path -LiteralPath $stateFile) { Remove-Item -LiteralPath $stateFile -Force }
    Remove-Item -LiteralPath $runExe -Force -ErrorAction SilentlyContinue
    Write-Host 'Production is down; the next up or start runs the newest release. Releases and logs are kept, and MongoDB keeps running (development and other apps use it).'
}
function Invoke-Rollback {
    $state = Read-State
    $all = @(Get-Releases)
    $current = Get-LastRelease $state
    $i = [array]::IndexOf($all, $current)
    if ($i -lt 0) { throw 'Which release ran last is not known (it was not started with this script). Pick one from releases: .\scripts\Production.ps1 up -Release <name>' }
    if ($i + 1 -ge $all.Count) { throw "There is no release older than $current to go back to." }
    Write-Host "Going back from $current to $($all[$i + 1])."
    Invoke-Up -Wanted $all[$i + 1] -Db $Mongo
}
function Invoke-Pull {
    if (-not (Get-Command git -ErrorAction SilentlyContinue)) { throw 'git is not on PATH.' }
    $before = Invoke-Git @('rev-parse', 'HEAD')
    Write-Host "Pulling the latest code into $root..."
    Invoke-Native { & git -C $root pull --ff-only } 'git pull failed (see above); nothing was changed.'
    $after = Invoke-Git @('rev-parse', 'HEAD')
    if ($before -eq $after) { Write-Host 'Already up to date.' }
    elseif ($before) { Invoke-Native { & git -C $root log --oneline "$before..$after" } 'Could not list the new commits.' }
}
# update: pull, build a release when the newest one does not hold this commit, and switch production to it.
function Invoke-Update {
    Invoke-Pull
    $head = Invoke-Git @('rev-parse', '--short', 'HEAD')
    $newest = @(Get-Releases) | Select-Object -First 1
    $info = Get-ReleaseInfo $newest
    if ($head -and $info -and $info.commit -eq $head -and -not $info.changes) {
        Write-Host "Release $newest already holds commit $head."
        Invoke-Up -Wanted $newest -Db $Mongo
    }
    else { Invoke-Up -Fresh -Db $Mongo }
}

function Show-Status {
    $settings = Read-Settings
    $port = Get-Port $settings
    $state = Read-State
    $running = @(Find-Api $port $state)
    $ours = Get-OwnApi $running $state
    $suffix = ''
    if ($port -ne 443) { $suffix = ":$port" }
    if ($running.Count) {
        $p = $running[0]
        if ($ours) { $p = $ours }
        Write-Host 'AnnexPrime production is running' -ForegroundColor Green
        $text = "$($p.Id), $([math]::Round($p.WorkingSet64 / 1MB)) MB memory"
        if ($p.StartTime) { $text += ", since $($p.StartTime.ToString('d MMM yyyy HH:mm')) ($(Format-Age ((Get-Date) - $p.StartTime)))" }
        Write-Row 'Process' $text
        if ($ours) {
            $text = [string]$state.Release
            $info = Get-ReleaseInfo $state.Release
            if ($info -and $info.changes) { $text += ' (built with uncommitted changes)' }
            Write-Row 'Release' $text
        }
        else {
            Write-Row 'Release' 'not known: it was started outside Production.ps1' 'Yellow'
            # Started by another script, it serves frontend\dist from disk: a build after it started gives it pages
            # newer than its code, and lists fail to load.
            foreach ($file in (Join-Path $root 'frontend\dist\index.html'), (Join-Path $root 'backend\bin\annexprime.exe')) {
                if ($p.StartTime -and (Test-Path -LiteralPath $file) -and (Get-Item -LiteralPath $file).LastWriteTime -gt $p.StartTime) {
                    Write-Row 'Warning' "$file was rebuilt after it started, so its pages and code may not match. up replaces it." 'Yellow'
                }
            }
        }
        if (Get-NetTCPConnection -State Listen -LocalPort $port -OwningProcess $p.Id -ErrorAction SilentlyContinue) {
            $health = Test-Health $port
            $color = 'Gray'
            if ($health -notlike 'ok*') { $color = 'Red' }
            Write-Row 'Health' $health $color
            Write-Row 'Status page' "https://localhost$suffix/api/status"
            Write-Row 'Addresses' "https://localhost$suffix   https://$(Get-HostIp $settings.HOST_IP)$suffix"
        }
        else { Write-Row 'Health' "starting: not answering on port $port yet" 'Yellow' }
        if ($ours -and $state.Log) { Write-Row 'Log' ([string]$state.Log) }
    }
    else {
        Write-Host 'AnnexPrime production is not running' -ForegroundColor Yellow
        $owner = Get-PortOwner $port
        if ($owner) { Write-Row 'Port' "$port is in use by $($owner.ProcessName) (process $($owner.Id))" 'Yellow' }
        if ($state -and -not $state.Stopped) {
            Write-Row 'Last run' "release $($state.Release) ended without being stopped here. The end of its log:" 'Red'
            Show-LogTail ([string]$state.Log) 10
        }
        elseif ($state) {
            $text = "release $($state.Release)"
            if ($state.StoppedAt) { $text += ", stopped $(([datetime]$state.StoppedAt).ToString('d MMM yyyy HH:mm'))" }
            Write-Row 'Last run' $text
        }
    }
    $all = @(Get-Releases)
    if (-not $all.Count) { Write-Row 'Releases' 'none built yet: up builds the first one' 'Cyan' }
    else {
        if ($ours -and [array]::IndexOf($all, [string]$state.Release) -gt 0) { Write-Row 'Waiting' "release $($all[0]) is built but not running: up switches to it" 'Cyan' }
        $head = Invoke-Git @('rev-parse', '--short', 'HEAD')
        $newest = Get-ReleaseInfo $all[0]
        if ($head -and $newest -and $newest.commit -ne $head) { Write-Row 'Code' "commit $head here has no release yet: up -Build builds it and switches to it" 'Cyan' }
    }
    $mongoText = 'Windows service not installed'
    $service = Get-Service MongoDB -ErrorAction SilentlyContinue
    if ($service) { $mongoText = "Windows service $($service.Status)" }
    if ($state -and $state.Mongo -eq 'Docker') { $mongoText = 'Docker container annexprime-mongo-1 in WSL' }
    Write-Row 'MongoDB' "$mongoText, database $($settings.MONGODB_DATABASE)"
    if ($settings.USE_REDIS -in 'yes', 'true') { Write-Row 'Sessions' "Redis at $($settings.REDIS_ADDR)" }
    else { Write-Row 'Sessions' 'in the API''s memory (USE_REDIS=no): a restart signs everyone out' }
}
function Show-Logs {
    $state = Read-State
    $log = $null
    if ($state -and $state.Log -and (Test-Path -LiteralPath $state.Log)) { $log = [string]$state.Log }
    else {
        $latest = Get-ChildItem -LiteralPath $logsDir -Filter '*.log' -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -notlike '*.out.log' } | Sort-Object Name -Descending | Select-Object -First 1
        if ($latest) { $log = $latest.FullName }
    }
    if (-not $log) {
        Write-Host 'No log yet: production has not been started with this script.'
        return
    }
    Write-Host "Log: $log" -ForegroundColor DarkGray
    $out = $log -replace '\.log$', '.out.log'
    if ((Test-Path -LiteralPath $out) -and (Get-Item -LiteralPath $out).Length -gt 0) { Write-Host "It also printed to $out" -ForegroundColor DarkGray }
    if ($Follow) { Get-Content -LiteralPath $log -Tail $Tail -Encoding UTF8 -Wait }
    else { Get-Content -LiteralPath $log -Tail $Tail -Encoding UTF8 }
}
function Show-Releases {
    $all = @(Get-Releases)
    if (-not $all.Count) {
        Write-Host 'No releases yet. Build one with: .\scripts\Production.ps1 build'
        return
    }
    $state = Read-State
    $current = ''
    if (Get-OwnApi @(Find-Api (Get-Port (Read-Settings)) $state) $state) { $current = [string]$state.Release }
    Write-Host "Releases in $releasesDir, newest first:"
    foreach ($name in $all) {
        $text = $name
        $info = Get-ReleaseInfo $name
        if ($info) {
            $text = '{0,-26} commit {1}, built {2}' -f $name, $info.commit, ([datetime]$info.builtAt).ToString('d MMM yyyy HH:mm')
            if ($info.changes) { $text += ', with uncommitted changes' }
        }
        if ($name -eq $current) { Write-Host "* $text   (running)" -ForegroundColor Green }
        else { Write-Host "  $text" }
    }
}
function Show-Config {
    $s = Read-Settings
    $port = Get-Port $s
    $state = Read-State
    $db = 'Windows'
    if ($Mongo) { $db = $Mongo }
    elseif ($state -and $state.Mongo) { $db = [string]$state.Mongo }
    $uri = $s.MONGODB_WINDOWS_URI
    if ($db -eq 'Docker') { $uri = $s.MONGODB_DOCKER_URI }
    $suffix = ''
    if ($port -ne 443) { $suffix = ":$port" }
    $hostIp = Get-HostIp $s.HOST_IP
    $from = $s.SMTP_FROM
    if (-not $from) { $from = $s.SMTP_USER }
    $email = 'not set: production does not start without it'
    if ($s.SMTP_HOST) { $email = "$($s.SMTP_HOST):$($s.SMTP_PORT) as $from" }
    $sessions = 'in the API''s memory (USE_REDIS=no): a restart signs everyone out'
    if ($s.USE_REDIS -in 'yes', 'true') { $sessions = "Redis at $($s.REDIS_ADDR)" }
    $search = 'MongoDB (USE_QDRANT=no)'
    if ($s.USE_QDRANT -in 'yes', 'true') { $search = "Qdrant at $($s.QDRANT_URL), collection $($s.QDRANT_COLLECTION)" }
    $shops = 'no DOMAIN: shops open at /s/<token>'
    if ($s.DOMAIN) { $shops = "<shop>.$($s.DOMAIN)" }
    Write-Host "Production settings from $(Join-Path $root '.env') (passwords hidden):"
    Write-Row 'Addresses' "https://localhost$suffix   https://$hostIp$suffix"
    Write-Row 'MongoDB' "$db, $(Hide-Password $uri), database $($s.MONGODB_DATABASE)"
    Write-Row 'Sessions' $sessions
    Write-Row 'Search' $search
    Write-Row 'Email' $email
    Write-Row 'Root' $s.ROOT_EMAIL
    Write-Row 'Shops' $shops
    Write-Row 'Uploads' (Resolve-ApiPath $s.UPLOAD_DIR)
    Write-Row 'Backups' (Resolve-ApiPath $s.BACKUP_DIR)
    Write-Row 'HTTPS' (Join-Path $root ".local\https\$hostIp.pem")
    Write-Row 'Releases' "$releasesDir (the newest $Keep and the running one are kept)"
    Write-Row 'Logs' $logsDir
}
function Show-Help {
    Write-Host @'
AnnexPrime production on this PC, like docker compose:  .\scripts\Production.ps1 <command> [options]

  up         Start production in the background on the newest release; builds one first when there is none.
             Running it already: nothing to do. Running another release: switches to this one.
               -Build      build a new release from this folder's code first, then switch to it
               -Release    run a named release (see releases) instead of the newest
               -Mongo      Windows (the MongoDB service, the default) or Docker (the WSL container); remembered
  start      Start the release that ran last, when production is stopped.
  stop       Stop production: Ctrl+C first, so it finishes what it is doing, then forcefully after 30 seconds.
  restart    stop, then start the same release. -Build builds a new release and switches to it instead.
  down       stop, and forget the last run: the next up or start runs the newest release.
  status     Running or not, process, release, health, addresses, a newer release or commit waiting. Also: ps
  logs       The API's log of the latest run. -f keeps printing new lines; -n 300 shows the last 300.
  build      Build a new release; production keeps its release until up switches to the new one.
  releases   The releases kept: the newest 3 (-Keep changes it) and the one that ran last.
  rollback   Switch production to the release before the one that ran last.
  pull       git pull --ff-only in this folder.
  update     pull, build a release when the code changed, then switch production to it.
  config     The settings production starts with, passwords hidden.

Production runs hidden in a window of its own and keeps running after this window closes; run these commands in a
PowerShell window. Releases and logs are in .local\production.
'@
}

try {
    if ($Build -and $Release) { throw 'Use -Build or -Release, not both.' }
    switch ($Command) {
        'up' { Invoke-Up -Wanted $Release -Fresh:$Build -Db $Mongo }
        'start' { Invoke-Start }
        'stop' { Invoke-Stop }
        'restart' { Invoke-Restart }
        'down' { Invoke-Down }
        'status' { Show-Status }
        'ps' { Show-Status }
        'logs' { Show-Logs }
        'build' {
            $built = Build-Release
            Write-Host "Switch production to it with: .\scripts\Production.ps1 up   (now: $built)"
        }
        'releases' { Show-Releases }
        'rollback' { Invoke-Rollback }
        'pull' { Invoke-Pull }
        'update' { Invoke-Update }
        'config' { Show-Config }
        'help' { Show-Help }
    }
}
catch {
    Write-Host $_.Exception.Message -ForegroundColor Red
    if ($VerbosePreference -ne 'SilentlyContinue') { Write-Host $_.ScriptStackTrace -ForegroundColor DarkGray }
    exit 1
}
