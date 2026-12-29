$ErrorActionPreference = "Stop"

$Dest = "apps/desktop/src-tauri/resources/models"
$BaseUrl = "https://raw.githubusercontent.com/dkaraush/tinyasr/main/models"

New-Item -ItemType Directory -Force -Path $Dest | Out-Null

foreach ($File in @("fa.tzf.gz", "en-fa.tzf.gz", "silero_vad.onnx.gz")) {
    $Target = Join-Path $Dest $File
    if ((Test-Path $Target) -and ((Get-Item $Target).Length -gt 0)) {
        Write-Host "[models] already staged: $Target"
        continue
    }
    Write-Host "[models] downloading $File..."
    $Tmp = "$Target.tmp"
    Invoke-WebRequest -Uri "$BaseUrl/$File" -OutFile $Tmp
    Move-Item -Force $Tmp $Target
}

Get-ChildItem $Dest | Format-Table Name, Length
