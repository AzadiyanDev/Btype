<#
.SYNOPSIS
    Authenticode-signs a Windows PE (.exe/.dll) or MSI file for Btype releases.

.DESCRIPTION
    Supports two signing backends automatically selected from environment variables:
      1. Microsoft Azure Trusted Signing (instant SmartScreen reputation):
         AZURE_SIGNING_ENDPOINT, AZURE_SIGNING_ACCOUNT, AZURE_SIGNING_PROFILE,
         AZURE_SIGNING_DLIB (path to Azure.CodeSigning.Dlib.dll),
         AZURE_TENANT_ID, AZURE_CLIENT_ID, AZURE_CLIENT_SECRET
      2. Standard PKCS#12 (.pfx) Authenticode certificate:
         WINDOWS_CERTIFICATE_PATH, WINDOWS_CERTIFICATE_PASSWORD

    Every signed artifact is verified with `signtool.exe verify /pa /v`.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [string]$FilePath
)

$ErrorActionPreference = 'Stop'

if (-not (Test-Path -LiteralPath $FilePath)) {
    throw "Target file to sign not found: $FilePath"
}

function Resolve-SignTool {
    $cmd = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }

    $kitsRoot = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    if (Test-Path $kitsRoot) {
        $found = Get-ChildItem -Path $kitsRoot -Filter 'signtool.exe' -Recurse -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match '\\x64\\signtool\.exe$' } |
            Sort-Object FullName -Descending |
            Select-Object -First 1
        if ($found) { return $found.FullName }
    }
    throw 'signtool.exe not found in PATH or Windows 10 SDK.'
}

$signTool = Resolve-SignTool
$timestampUrl = if ($env:WINDOWS_TIMESTAMP_URL) { $env:WINDOWS_TIMESTAMP_URL } else { 'http://timestamp.digicert.com' }

if ($env:AZURE_SIGNING_ENDPOINT -and $env:AZURE_SIGNING_ACCOUNT -and $env:AZURE_SIGNING_PROFILE) {
    if (-not $env:AZURE_SIGNING_DLIB -or -not (Test-Path -LiteralPath $env:AZURE_SIGNING_DLIB)) {
        throw 'AZURE_SIGNING_DLIB must point to Azure.CodeSigning.Dlib.dll when Azure Trusted Signing is enabled.'
    }
    $metaPath = Join-Path ([System.IO.Path]::GetTempPath()) ("btype-trusted-signing-{0}.json" -f [System.Guid]::NewGuid().ToString('N'))
    try {
        $metaJson = @{
            Endpoint               = $env:AZURE_SIGNING_ENDPOINT
            CodeSigningAccountName = $env:AZURE_SIGNING_ACCOUNT
            CertificateProfileName = $env:AZURE_SIGNING_PROFILE
        } | ConvertTo-Json
        [System.IO.File]::WriteAllText($metaPath, $metaJson, [System.Text.UTF8Encoding]::new($false))

        $acsTimestamp = 'http://timestamp.acs.microsoft.com'
        & $signTool sign /v /fd SHA256 /tr $acsTimestamp /td SHA256 /dlib $env:AZURE_SIGNING_DLIB /dmdf $metaPath /d 'Btype' /du 'https://github.com/AzadiyanDev/Btype' $FilePath
        if ($LASTEXITCODE -ne 0) {
            throw "Azure Trusted Signing failed for $FilePath (exit code $LASTEXITCODE)"
        }
    }
    finally {
        if (Test-Path -LiteralPath $metaPath) {
            Remove-Item -LiteralPath $metaPath -Force -ErrorAction SilentlyContinue
        }
    }
}
elseif ($env:WINDOWS_CERTIFICATE_PATH) {
    if (-not (Test-Path -LiteralPath $env:WINDOWS_CERTIFICATE_PATH)) {
        throw "PKCS#12 certificate file not found: $($env:WINDOWS_CERTIFICATE_PATH)"
    }
    $signArgs = @(
        'sign', '/v',
        '/f', $env:WINDOWS_CERTIFICATE_PATH,
        '/fd', 'SHA256',
        '/tr', $timestampUrl,
        '/td', 'SHA256',
        '/d', 'Btype',
        '/du', 'https://github.com/AzadiyanDev/Btype'
    )
    if ($env:WINDOWS_CERTIFICATE_PASSWORD) {
        $signArgs += @('/p', $env:WINDOWS_CERTIFICATE_PASSWORD)
    }
    $signArgs += $FilePath

    & $signTool @signArgs
    if ($LASTEXITCODE -ne 0) {
        throw "signtool PKCS#12 signing failed for $FilePath (exit code $LASTEXITCODE)"
    }
}
else {
    Write-Host "[btype-sign] No signing credentials configured; skipping Authenticode signature for $FilePath"
    exit 0
}

& $signTool verify /pa /v $FilePath
if ($LASTEXITCODE -ne 0) {
    throw "Authenticode signature verification failed for $FilePath (exit code $LASTEXITCODE)"
}
Write-Host "[btype-sign] Verified Authenticode signature on $FilePath"
