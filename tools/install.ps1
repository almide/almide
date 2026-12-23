# Almide installer for Windows — downloads a prebuilt binary from GitHub Releases.
#
# Usage:
#   irm https://raw.githubusercontent.com/almide/almide/main/tools/install.ps1 | iex
#   .\install.ps1 v0.12.3                                    # specific version
#   .\install.ps1 --skip-attestation                         # checksum only
#   & ([scriptblock]::Create((irm <url above>))) --skip-attestation   # the same, piped
#   $env:ALMIDE_INSTALL = "$HOME\bin"; .\install.ps1          # custom install dir
#
# Nothing has to be installed first. The release attestation is verified with
# the official GitHub CLI at a version and sha256 pinned below, fetched into a
# temporary directory and removed afterwards; no GitHub login is needed. If it
# cannot be verified the installer refuses (security row 16).
# `--skip-attestation` installs on the checksum alone, which proves the
# archive is the one the release lists, not who built it.

$ErrorActionPreference = 'Stop'
# TLS 1.2 or newer for every download (#4181); the URLs below are https only.
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$Repo = "almide/almide"
$InstallDir = if ($env:ALMIDE_INSTALL) { $env:ALMIDE_INSTALL } else { "$env:USERPROFILE\.local\bin" }
$Version = "latest"
$SkipAttestation = $false
foreach ($A in $args) {
    if ($A -eq "--skip-attestation" -or $A -eq "-SkipAttestation") { $SkipAttestation = $true }
    elseif ("$A".StartsWith("-")) { Write-Host "error: unknown option: $A" -ForegroundColor Red; exit 1 }
    else { $Version = "$A" }
}

# The GitHub CLI that verifies the attestation, by digest. Keep the version the
# same as in install.sh.
$GhVersion = "2.108.0"
$GhSha256 = "fbf16c540c4c167fd0b55da15e52cd62ee47a36bdb54e3092583699eff301ef7"

function Stop-Origin([string]$Why) {
    Write-Host "error: $Why; refusing to install" -ForegroundColor Red
    Write-Host "       --skip-attestation installs on the checksum alone:"
    Write-Host "       & ([scriptblock]::Create((irm https://raw.githubusercontent.com/$Repo/main/tools/install.ps1))) --skip-attestation"
    exit 1
}

# Each `"bundle": {...}` object of the attestations API reply, one per line and
# byte for byte: ConvertTo-Json differs between PowerShell versions. A brace
# inside a JSON string is not structure.
function Get-Bundles([string]$Json) {
    foreach ($M in [regex]::Matches($Json, '"bundle"\s*:\s*\{')) {
        $Start = $M.Index + $M.Length - 1
        $Depth = 0; $InString = $false
        for ($I = $Start; $I -lt $Json.Length; $I++) {
            $C = $Json[$I]
            if ($InString) {
                if ($C -eq '\') { $I++ } elseif ($C -eq '"') { $InString = $false }
            } elseif ($C -eq '"') { $InString = $true }
            elseif ($C -eq '{') { $Depth++ }
            elseif ($C -eq '}') {
                $Depth--
                if ($Depth -eq 0) { $Json.Substring($Start, $I - $Start + 1) -replace '[\r\n]', ''; break }
            }
        }
    }
}

$Archive = "almide-windows-x86_64.zip"

if ($Version -eq "latest") {
    $Base = "https://github.com/$Repo/releases/latest/download"
} else {
    $Base = "https://github.com/$Repo/releases/download/$Version"
}

$Url = "$Base/$Archive"
$ChecksumUrl = "$Base/almide-checksums.sha256"

# --- Download ---

$Tmp = Join-Path ([System.IO.Path]::GetTempPath()) "almide-install-$([System.Guid]::NewGuid())"
New-Item -ItemType Directory -Path $Tmp -Force | Out-Null

try {
    Write-Host "Downloading $Archive..."
    try {
        Invoke-WebRequest -Uri $Url -OutFile "$Tmp\$Archive" -UseBasicParsing
    } catch {
        Write-Host "error: download failed" -ForegroundColor Red
        Write-Host "       check that the version exists: https://github.com/$Repo/releases"
        exit 1
    }

    Invoke-WebRequest -Uri $ChecksumUrl -OutFile "$Tmp\checksums.sha256" -UseBasicParsing

    # --- Verify checksum ---

    Write-Host "Verifying checksum..."
    $Checksums = Get-Content "$Tmp\checksums.sha256"
    # Match the file-name field exactly (optional leading `*`), never a
    # substring: a `.sig` / `.sbom` line must not supply the hash (#4127).
    $Expected = $null
    foreach ($L in $Checksums) {
        $F = $L.Trim() -split '\s+'
        if ($F.Count -eq 2 -and $F[1].TrimStart('*') -eq $Archive) { $Expected = $F[0].ToLower(); break }
    }
    if (-not $Expected) {
        Write-Host "error: no checksum listed for $Archive" -ForegroundColor Red
        exit 1
    }
    $Actual = (Get-FileHash "$Tmp\$Archive" -Algorithm SHA256).Hash.ToLower()

    if ($Expected -ne $Actual) {
        Write-Host "error: checksum mismatch" -ForegroundColor Red
        Write-Host "       expected: $Expected"
        Write-Host "       got:      $Actual"
        exit 1
    }

    # --- Verify origin ---
    # The checksum came from the same place as the archive: integrity, not
    # origin (#4127). Verify the release's Sigstore attestation (#1534). Fail
    # closed (security row 16): whatever stops the verification stops the
    # install, unless the command line says --skip-attestation.
    if ($SkipAttestation) {
        Write-Host "warning: --skip-attestation: installing without verifying the release attestation (the checksum proves integrity, not origin)"
    } else {
        Write-Host "Verifying the release attestation..."
        try {
            Invoke-WebRequest -Uri "https://api.github.com/repos/$Repo/attestations/sha256:$Actual" -OutFile "$Tmp\attestations.json" -UseBasicParsing
        } catch { Stop-Origin "could not fetch the release attestation" }
        $Bundles = @(Get-Bundles (Get-Content "$Tmp\attestations.json" -Raw))
        if ($Bundles.Count -eq 0) { Stop-Origin "the release has no attestation for $Archive" }
        $Bundle = Join-Path $Tmp "bundle.jsonl"
        Set-Content -Path $Bundle -Value $Bundles -Encoding ascii

        $GhZip = "gh_${GhVersion}_windows_amd64.zip"
        try {
            Invoke-WebRequest -Uri "https://github.com/cli/cli/releases/download/v$GhVersion/$GhZip" -OutFile "$Tmp\$GhZip" -UseBasicParsing
        } catch { Stop-Origin "could not fetch the verifier (GitHub CLI $GhVersion)" }
        if ((Get-FileHash "$Tmp\$GhZip" -Algorithm SHA256).Hash.ToLower() -ne $GhSha256) {
            Stop-Origin "the verifier (GitHub CLI $GhVersion) does not match its pinned checksum"
        }
        Expand-Archive -Path "$Tmp\$GhZip" -DestinationPath "$Tmp\gh" -Force
        $Gh = Join-Path (Join-Path (Join-Path $Tmp "gh") "bin") "gh.exe"

        # The user's own `gh` settings and token play no part: the bundle is public.
        $Saved = @{}
        foreach ($N in "GH_TOKEN", "GITHUB_TOKEN", "GH_HOST", "GH_CONFIG_DIR", "GH_NO_UPDATE_NOTIFIER") {
            $Saved[$N] = [Environment]::GetEnvironmentVariable($N)
            [Environment]::SetEnvironmentVariable($N, $null)
        }
        try {
            $env:GH_CONFIG_DIR = Join-Path $Tmp "gh-config"
            $env:GH_NO_UPDATE_NOTIFIER = "1"
            & $Gh attestation verify (Join-Path $Tmp $Archive) -R $Repo --bundle $Bundle | Out-Null
            $Verified = ($LASTEXITCODE -eq 0)
        } finally {
            foreach ($N in $Saved.Keys) { [Environment]::SetEnvironmentVariable($N, $Saved[$N]) }
        }
        if (-not $Verified) { Stop-Origin "the release attestation did not verify" }
    }

    # --- Install ---

    Expand-Archive -Path "$Tmp\$Archive" -DestinationPath "$Tmp\extracted" -Force
    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    Copy-Item "$Tmp\extracted\almide-windows-x86_64\almide.exe" "$InstallDir\almide.exe" -Force

    # The independent certificate verifier (#2152) goes next to almide.exe:
    # `almide verify` execs it from there and has no built-in fallback.
    $Verifier = "$Tmp\extracted\almide-windows-x86_64\almide-verify.exe"
    if (Test-Path $Verifier) {
        Copy-Item $Verifier "$InstallDir\almide-verify.exe" -Force
    } else {
        Write-Host "note: this release predates almide-verify; ``almide verify`` will report it missing"
    }

    Write-Host ""
    Write-Host "Installed almide to $InstallDir\almide.exe"
    & "$InstallDir\almide.exe" --version
    if (Test-Path "$InstallDir\almide-verify.exe") { & "$InstallDir\almide-verify.exe" --version }

    # --- PATH check ---

    $UserPath = [Environment]::GetEnvironmentVariable('PATH', 'User')
    if ($UserPath -notlike "*$InstallDir*") {
        Write-Host ""
        Write-Host "To add almide to your PATH, run:"
        Write-Host ""
        Write-Host "  [Environment]::SetEnvironmentVariable('PATH', '$InstallDir;' + [Environment]::GetEnvironmentVariable('PATH', 'User'), 'User')"
        Write-Host ""
        Write-Host "Then restart your terminal."
    }
} finally {
    Remove-Item -Recurse -Force $Tmp -ErrorAction SilentlyContinue
}
