param(
    [Parameter(Mandatory = $true)]
    [string]$Command
)
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "env.ps1")
Set-Location (Split-Path -Parent $PSScriptRoot)
Invoke-Expression $Command
if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
}
