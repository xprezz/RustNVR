# Fetches a pinned Windows x86_64 FFmpeg essentials build (gyan.dev / GyanD/codexffmpeg),
# verifies its SHA-256 checksum, and extracts only the files needed by the Windows installer:
#   ffmpeg.exe, ffprobe.exe, LICENSE
#
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-ffmpeg-windows.ps1 -OutDir ffmpeg-stage
param(
    [Parameter(Mandatory = $true)]
    [string]$OutDir
)

$ErrorActionPreference = "Stop"

$Version = "9.1"
$ArchiveName = "ffmpeg-$Version-essentials_build.zip"
$Url = "https://github.com/GyanD/codexffmpeg/releases/download/$Version/$ArchiveName"
$ExpectedSha256 = "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd"

$OutPath = if ([System.IO.Path]::IsPathRooted($OutDir)) { $OutDir } else { Join-Path (Get-Location).Path $OutDir }
New-Item -ItemType Directory -Force -Path $OutPath | Out-Null

$WorkDir = Join-Path ([System.IO.Path]::GetTempPath()) "rustnvr-ffmpeg-$PID-$([System.Guid]::NewGuid().ToString('N').Substring(0, 8))"
New-Item -ItemType Directory -Force -Path $WorkDir | Out-Null
try {
    $ZipPath = Join-Path $WorkDir $ArchiveName
    Write-Output "Downloading FFmpeg $Version ($ArchiveName)..."
    $ProgressPreference = "SilentlyContinue"
    Invoke-WebRequest -Uri $Url -OutFile $ZipPath -UseBasicParsing

    $ActualSha256 = (Get-FileHash -LiteralPath $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($ActualSha256 -ne $ExpectedSha256) {
        throw "SHA-256 mismatch for ${ArchiveName}: expected $ExpectedSha256, got $ActualSha256"
    }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $Zip = [System.IO.Compression.ZipFile]::OpenRead($ZipPath)
    try {
        $Wanted = @{
            "bin/ffmpeg.exe"  = "ffmpeg.exe"
            "bin/ffprobe.exe" = "ffprobe.exe"
            "LICENSE"         = "LICENSE"
        }
        $Found = @{}

        foreach ($Entry in $Zip.Entries) {
            $Normalized = $Entry.FullName.Replace('\', '/')
            foreach ($Suffix in $Wanted.Keys) {
                if ($Normalized.EndsWith("/$Suffix", [System.StringComparison]::OrdinalIgnoreCase)) {
                    $DestFile = Join-Path $OutPath $Wanted[$Suffix]
                    [System.IO.Compression.ZipFileExtensions]::ExtractToFile($Entry, $DestFile, $true)
                    $Found[$Suffix] = $DestFile
                }
            }
        }

        foreach ($Suffix in $Wanted.Keys) {
            if (-not $Found.ContainsKey($Suffix)) {
                throw "Expected entry '*/$Suffix' not found in $ArchiveName"
            }
        }
    } finally {
        $Zip.Dispose()
    }

    Write-Output "Staged FFmpeg $Version in $OutPath"
} finally {
    if (Test-Path -LiteralPath $WorkDir) {
        Remove-Item -LiteralPath $WorkDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
