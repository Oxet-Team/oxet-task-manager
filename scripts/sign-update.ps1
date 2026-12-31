<#
.SYNOPSIS
Writes and signs update.json for an installer, so that Oxet accepts it as an
update.

.DESCRIPTION
The private key comes from the environment variable OXET_UPDATE_KEY and is
never written anywhere. It has to belong to the public key in the repository,
or no installed Oxet could use the result.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Version,
    [string]$PublicKey = (Join-Path $PSScriptRoot '..\crates\tm-update\update-key.txt')
)

$ErrorActionPreference = 'Stop'
if (-not $env:OXET_UPDATE_KEY) {
    throw 'OXET_UPDATE_KEY is missing. Make a key with scripts/new-update-key.ps1.'
}
$public = "$(Get-Content -LiteralPath $PublicKey -Raw)".Trim()
if ($public -notmatch '^[0-9a-f]{128}$') {
    throw "$PublicKey has no public key. Make one with scripts/new-update-key.ps1."
}

$key = [Security.Cryptography.ECDsa]::Create()
try {
    try {
        $key.ImportFromPem($env:OXET_UPDATE_KEY)
    } catch {
        # Without the original error, which could repeat a part of the key.
        throw 'OXET_UPDATE_KEY is not a private key.'
    }
    $point = $key.ExportParameters($false).Q
    if ([Convert]::ToHexString($point.X + $point.Y).ToLowerInvariant() -ne $public) {
        throw 'OXET_UPDATE_KEY does not belong to the public key in the repository.'
    }

    $file = Get-Item -LiteralPath $Installer
    $statement = [ordered]@{
        version = $Version
        size    = $file.Length
        sha256  = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    } | ConvertTo-Json -Compress
    $bytes = [Text.UTF8Encoding]::new($false).GetBytes($statement)
    $signature = $key.SignData($bytes, [Security.Cryptography.HashAlgorithmName]::SHA256)
    if (-not $key.VerifyData($bytes, $signature, [Security.Cryptography.HashAlgorithmName]::SHA256)) {
        throw 'The new signature is not correct.'
    }
} finally {
    $key.Dispose()
}

$path = Join-Path $file.DirectoryName 'update.json'
[IO.File]::WriteAllBytes($path, $bytes)
[IO.File]::WriteAllBytes("$path.sig", $signature)
Get-Item -LiteralPath $path, "$path.sig" | Select-Object FullName, Length
