<#
.SYNOPSIS
Makes the key that signs updates of Oxet. Needed once.

.DESCRIPTION
The private half goes straight into the secrets of the GitHub repository. It is
not shown and not saved on this PC, and GitHub never shows it again. The public
half goes into crates/tm-update/update-key.txt, which has to be committed.

Every installed Oxet only accepts updates that fit the public half it was built
with. After -Replace, everyone has to download one version by hand.
#>
[CmdletBinding()]
param(
    [string]$Repository = 'Oxet-Team/oxet-task-manager',
    [switch]$Replace
)

$ErrorActionPreference = 'Stop'
if ($PSVersionTable.PSVersion.Major -lt 7) {
    throw 'This needs PowerShell 7 (pwsh).'
}
$publicFile = Join-Path $PSScriptRoot '..\crates\tm-update\update-key.txt'
if ("$(Get-Content -LiteralPath $publicFile -Raw)".Trim() -and -not $Replace) {
    throw 'There is a key already. With a new one, installed versions of Oxet cannot update themselves anymore. Use -Replace if that is what you want.'
}

$key = [Security.Cryptography.ECDsa]::Create([Security.Cryptography.ECCurve+NamedCurves]::nistP256)
try {
    $key.ExportPkcs8PrivateKeyPem() | gh secret set OXET_UPDATE_KEY --repo $Repository
    if ($LASTEXITCODE -ne 0) {
        throw 'GitHub did not take the key, so nothing was changed.'
    }
    $point = $key.ExportParameters($false).Q
    $public = [Convert]::ToHexString($point.X + $point.Y).ToLowerInvariant()
    [IO.File]::WriteAllText((Resolve-Path $publicFile), "$public`n")
} finally {
    $key.Dispose()
}
"Done. The private key is in the secrets of $Repository."
'Commit crates/tm-update/update-key.txt before the next release.'
