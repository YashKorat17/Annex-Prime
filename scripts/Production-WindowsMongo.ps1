# Runs AnnexPrime in production on this PC with MongoDB as the Windows service (127.0.0.1:27017, not a container);
# Redis and Qdrant are the existing containers in WSL, used only with USE_REDIS / USE_QDRANT=yes (both off: no WSL at all).
# The API serves the built app over HTTPS on PROD_PORT
# (443 by default) to this PC and to phones and PCs on the Wi-Fi. Settings come from the project's .env.
#   .\scripts\Production-WindowsMongo.ps1           ask whether to build, start every database, then run
#   .\scripts\Production-WindowsMongo.ps1 -NoBuild  run the last build without asking
[CmdletBinding()]
param([switch]$NoBuild)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\Common.ps1"
$Distribution = (Read-EnvFile (Join-Path $root '.env')).WSL_DISTRO
if (-not $Distribution) { $Distribution = 'Ubuntu' }
Start-Production -Mongo 'Windows' -NoBuild:$NoBuild
