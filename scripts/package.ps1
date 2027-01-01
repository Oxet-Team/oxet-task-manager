[CmdletBinding()]
param(
    [string]$Version,
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Push-Location $repoRoot
try {
    if (-not $Version) {
        $match = Select-String -LiteralPath (Join-Path $repoRoot 'Cargo.toml') -Pattern '^version = "([^"]+)"$' |
            Select-Object -First 1
        if (-not $match) {
            throw 'Could not read the workspace version from Cargo.toml.'
        }
        $Version = $match.Matches[0].Groups[1].Value
    }
    if ($Version -notmatch '^\d+(\.\d+){2,3}(-beta\.[1-9]\d*)?$') {
        throw "Installer version must look like '0.3.11' or '0.3.11-beta.1', got '$Version'."
    }
    $numericVersion = ($Version -split '-', 2)[0]

    $distDir = Join-Path $repoRoot 'dist'
    New-Item -ItemType Directory -Force -Path $distDir | Out-Null

    if (-not $SkipBuild) {
        & cargo build --release --locked --bin oxet-task-manager --bin oxet-network-helper --bin oxet-priority-helper
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed with exit code $LASTEXITCODE."
        }
    }

    $exe = Join-Path $repoRoot 'target\release\oxet-task-manager.exe'
    if (-not (Test-Path -LiteralPath $exe)) {
        throw "Release executable not found at $exe."
    }
    $exeVersion = (Get-Item -LiteralPath $exe).VersionInfo.FileVersion
    if ($exeVersion -ne $Version) {
        throw "Release executable FileVersion '$exeVersion' does not match requested version '$Version'."
    }

    $helpers = 'oxet-network-helper.exe', 'oxet-priority-helper.exe' |
        ForEach-Object { Join-Path $repoRoot "target\release\$_" }
    foreach ($helper in $helpers) {
        if (-not (Test-Path -LiteralPath $helper)) {
            throw "Release helper not found at $helper."
        }
    }

    $isccCandidates = @()
    if (${env:ProgramFiles(x86)}) {
        $isccCandidates += Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'
    }
    if ($env:ProgramFiles) {
        $isccCandidates += Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe'
    }
    if ($env:LOCALAPPDATA) {
        $isccCandidates += Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'
    }
    $isccCommand = Get-Command iscc -ErrorAction SilentlyContinue
    if ($isccCommand) {
        $isccCandidates += $isccCommand.Source
    }
    $iscc = $isccCandidates | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
    if (-not $iscc) {
        throw 'Inno Setup 6 (ISCC.exe) not found. Install it with: winget install --id JRSoftware.InnoSetup --exact'
    }

    $sourceDir = (Resolve-Path (Join-Path $repoRoot 'target\release')).Path
    $issPath = (Resolve-Path (Join-Path $repoRoot 'installer\oxet-task-manager.iss')).Path
    & $iscc "/DAppVersion=$Version" "/DAppNumericVersion=$numericVersion" "/DAppSourceDir=$sourceDir" $issPath
    if ($LASTEXITCODE -ne 0) {
        throw "Inno Setup compiler failed with exit code $LASTEXITCODE."
    }

    $setupName = "OxetTaskManager-Setup-$Version-x64.exe"
    $setupPath = Join-Path $distDir $setupName
    if (-not (Test-Path -LiteralPath $setupPath)) {
        throw "Installer was not produced at $setupPath."
    }

    $stageDir = Join-Path $distDir ".portable-stage-$Version"
    if (Test-Path -LiteralPath $stageDir) {
        Remove-Item -LiteralPath $stageDir -Recurse -Force
    }
    New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
    foreach ($file in $helpers + @(
            $exe,
            (Join-Path $repoRoot 'README.md'),
            (Join-Path $repoRoot 'LICENSE-APACHE'),
            (Join-Path $repoRoot 'LICENSE-MIT')
        )) {
        Copy-Item -LiteralPath $file -Destination $stageDir
    }

    $zipName = "OxetTaskManager-$Version-x64-portable.zip"
    $zipPath = Join-Path $distDir $zipName
    Compress-Archive -Path (Join-Path $stageDir '*') -DestinationPath $zipPath -Force
    Remove-Item -LiteralPath $stageDir -Recurse -Force

    $checksumLines = foreach ($asset in @($setupPath, $zipPath)) {
        $hash = (Get-FileHash -LiteralPath $asset -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $(Split-Path -Leaf $asset)"
    }
    $checksumPath = Join-Path $distDir 'SHA256SUMS.txt'
    Set-Content -LiteralPath $checksumPath -Value $checksumLines -Encoding ascii

    Get-Item -LiteralPath $setupPath, $zipPath, $checksumPath |
        Select-Object FullName, Length
} finally {
    Pop-Location
}
