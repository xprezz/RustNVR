# Builds the Windows release packages from a compiled tree:
#
#   cargo build --release -p rustnvr-app
#   cd web; npm ci; npm run build; cd ..
#   powershell -ExecutionPolicy Bypass -File scripts/package-windows.ps1 -Version 2026.12.01
#
# Produces in OutDir (default: dist):
#   - rustnvr-<Version>-windows-x86_64.zip (+ .sha256)  [portable, without FFmpeg]
#   - rustnvr-<Version>-windows-x86_64-setup.exe (+ .sha256)  [when Inno Setup ISCC.exe is available; includes optional bundled FFmpeg]
param(
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [string]$OutDir = "dist",
    [string]$Bin = "target\release\rustnvr.exe",
    [string]$FfmpegDir = "",
    [switch]$SkipInstaller
)

$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Push-Location $RepoRoot
try {
    if (-not (Test-Path -LiteralPath $Bin -PathType Leaf)) {
        throw "rustnvr.exe not found at '$Bin' (run: cargo build --release -p rustnvr-app)"
    }
    if (-not (Test-Path -LiteralPath "web\dist\index.html" -PathType Leaf)) {
        throw "web\dist\index.html not found (run: cd web; npm ci; npm run build)"
    }

    $Name = "rustnvr-$Version-windows-x86_64"
    $OutPath = if ([System.IO.Path]::IsPathRooted($OutDir)) { $OutDir } else { Join-Path $RepoRoot $OutDir }
    New-Item -ItemType Directory -Force -Path $OutPath | Out-Null

    $StageRoot = Join-Path ([System.IO.Path]::GetTempPath()) "rustnvr-pkg-$PID-$([System.Guid]::NewGuid().ToString('N').Substring(0, 8))"
    $StageDir = Join-Path $StageRoot $Name
    try {
        New-Item -ItemType Directory -Force -Path (Join-Path $StageDir "web\dist") | Out-Null

        Copy-Item -LiteralPath $Bin -Destination (Join-Path $StageDir "rustnvr.exe")
        Copy-Item -LiteralPath "packaging\windows\Start-RustNVR.cmd" -Destination (Join-Path $StageDir "Start-RustNVR.cmd")
        Copy-Item -LiteralPath "config.example.toml" -Destination (Join-Path $StageDir "config.example.toml")
        Copy-Item -LiteralPath "LICENSE" -Destination (Join-Path $StageDir "LICENSE")
        Copy-Item -LiteralPath "licenses\LICENSE-MIT" -Destination (Join-Path $StageDir "LICENSE-MIT")
        Copy-Item -LiteralPath "licenses\LICENSE-APACHE" -Destination (Join-Path $StageDir "LICENSE-APACHE")
        Copy-Item -LiteralPath "LICENSE-libopus" -Destination (Join-Path $StageDir "LICENSE-libopus")
        Copy-Item -Path "web\dist\*" -Destination (Join-Path $StageDir "web\dist") -Recurse -Force

        function Write-Sha256([string]$FilePath) {
            $hash = (Get-FileHash -LiteralPath $FilePath -Algorithm SHA256).Hash.ToLowerInvariant()
            $fileName = [System.IO.Path]::GetFileName($FilePath)
            $line = "$hash  $fileName`n"
            [System.IO.File]::WriteAllText("$FilePath.sha256", $line, (New-Object System.Text.UTF8Encoding($false)))
        }

        $ZipPath = Join-Path $OutPath "$Name.zip"
        if (Test-Path -LiteralPath $ZipPath) {
            Remove-Item -LiteralPath $ZipPath -Force
        }
        Compress-Archive -Path $StageDir -DestinationPath $ZipPath -CompressionLevel Optimal
        Write-Sha256 $ZipPath
        Write-Output $ZipPath

        if (-not $SkipInstaller) {
            $iscc = $null
            $cmd = Get-Command iscc.exe -ErrorAction SilentlyContinue
            if ($cmd) {
                $iscc = $cmd.Source
            } else {
                foreach ($candidate in @(
                    "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
                    "C:\Program Files\Inno Setup 6\ISCC.exe",
                    (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe")
                )) {
                    if (Test-Path -LiteralPath $candidate -PathType Leaf) {
                        $iscc = $candidate
                        break
                    }
                }
            }
            if (-not $iscc) {
                throw "Inno Setup compiler (ISCC.exe) not found. Install Inno Setup 6 or pass -SkipInstaller."
            }

            $FfmpegStageDir = $null
            if ($FfmpegDir) {
                $FfmpegStageDir = (Resolve-Path -LiteralPath $FfmpegDir).Path
            } else {
                $FfmpegStageDir = Join-Path $StageRoot "ffmpeg"
                & (Join-Path $PSScriptRoot "fetch-ffmpeg-windows.ps1") -OutDir $FfmpegStageDir
            }
            foreach ($req in @("ffmpeg.exe", "ffprobe.exe", "LICENSE")) {
                if (-not (Test-Path -LiteralPath (Join-Path $FfmpegStageDir $req) -PathType Leaf)) {
                    throw "Required FFmpeg file '$req' not found in '$FfmpegStageDir'"
                }
            }

            # Inno Setup VersionInfoVersion requires numeric X.Y.Z.W.
            $numericVersion = "0.0.0.0"
            if ($Version -match '^(\d+)\.(\d+)\.(\d+)') {
                $numericVersion = "$($Matches[1]).$($Matches[2]).$($Matches[3]).0"
            }

            $SetupBase = "$Name-setup"
            & $iscc `
                "/DMyAppVersion=$Version" `
                "/DMyAppNumericVersion=$numericVersion" `
                "/DStageDir=$StageDir" `
                "/DFfmpegDir=$FfmpegStageDir" `
                "/DOutDir=$OutPath" `
                "/DOutBaseFilename=$SetupBase" `
                "packaging\windows\rustnvr.iss"
            if ($LASTEXITCODE -ne 0) {
                throw "ISCC.exe failed with exit code $LASTEXITCODE"
            }

            $SetupPath = Join-Path $OutPath "$SetupBase.exe"
            Write-Sha256 $SetupPath
            Write-Output $SetupPath

            if ($env:RUSTNVR_UPDATE_SIGNING_KEY) {
                $openssl = $null
                $cmd = Get-Command openssl.exe -ErrorAction SilentlyContinue
                if ($cmd) {
                    $openssl = $cmd.Source
                } elseif (Test-Path -LiteralPath "C:\Program Files\Git\usr\bin\openssl.exe" -PathType Leaf) {
                    $openssl = "C:\Program Files\Git\usr\bin\openssl.exe"
                }
                if (-not $openssl) {
                    throw "RUSTNVR_UPDATE_SIGNING_KEY is set, but openssl.exe was not found"
                }
                $hash = (Get-FileHash -LiteralPath $SetupPath -Algorithm SHA256).Hash.ToLowerInvariant()
                $fileName = [System.IO.Path]::GetFileName($SetupPath)
                $tag = "v$($Version.TrimStart('v', 'V'))"
                $payload = "rustnvr-windows-update-v1`n$tag`n$fileName`n$hash`n"
                $keyFile = Join-Path $StageRoot "signing-key.pem"
                $payloadFile = Join-Path $StageRoot "payload.txt"
                $sigBin = Join-Path $StageRoot "payload.sig"
                $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
                [System.IO.File]::WriteAllText($keyFile, $env:RUSTNVR_UPDATE_SIGNING_KEY, $utf8NoBom)
                [System.IO.File]::WriteAllText($payloadFile, $payload, $utf8NoBom)
                & $openssl pkeyutl -sign -inkey $keyFile -rawin -in $payloadFile -out $sigBin
                if ($LASTEXITCODE -ne 0) {
                    throw "openssl pkeyutl -sign failed with exit code $LASTEXITCODE"
                }
                $sigB64 = [System.Convert]::ToBase64String([System.IO.File]::ReadAllBytes($sigBin))
                [System.IO.File]::WriteAllText("$SetupPath.sig", "$sigB64`n", $utf8NoBom)
                Write-Output "$SetupPath.sig"
            }
        }
    } finally {
        if (Test-Path -LiteralPath $StageRoot) {
            Remove-Item -LiteralPath $StageRoot -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
} finally {
    Pop-Location
}
