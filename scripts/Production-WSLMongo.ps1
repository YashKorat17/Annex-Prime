# Runs AnnexPrime in production on this PC with MongoDB as the Docker container annexprime-mongo-1 in WSL
# (127.0.0.1:27018), with the Redis and Qdrant containers when USE_REDIS / USE_QDRANT=yes. The API serves the built app over HTTPS on
# PROD_PORT (443 by default) to this PC and to phones and PCs on the Wi-Fi. Settings come from the project's .env.
#   .\scripts\Production-WSLMongo.ps1           ask whether to build, start every database, then run
#   .\scripts\Production-WSLMongo.ps1 -NoBuild  run the last build without asking
[CmdletBinding()]
param([switch]$NoBuild)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\Common.ps1"
$Distribution = (Read-EnvFile (Join-Path $root '.env')).WSL_DISTRO
if (-not $Distribution) { $Distribution = 'Ubuntu' }
Start-Production -Mongo 'Docker' -NoBuild:$NoBuild
