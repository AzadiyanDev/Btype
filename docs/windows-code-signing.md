# Windows SmartScreen & Authenticode Code Signing Guide

## Why Windows Shows "Windows protected your PC" ("Run anyway")

Windows Defender SmartScreen automatically displays a warning for any `.exe` or `.msi` downloaded from the internet (which carries Windows Mark-of-the-Web) unless it is **digitally signed with a Microsoft-trusted Authenticode certificate** (and carries SmartScreen reputation). No local code tweak or self-signed certificate can remove SmartScreen for end users.

Btype already minimizes security friction by:
- Installing per-user (`installMode: "currentUser"`, no UAC admin elevation prompt).
- Embedding publisher metadata (`AzadiyanDev`), SHA-256 digest algorithm, and RFC 3161 timestamping in `apps/desktop/src-tauri/tauri.conf.json`.
- Avoiding `SetWindowsHookExW(WH_KEYBOARD_LL)` keyboard hooks (zero AV/Defender keylogger false positives).
- Providing automated signing & signature verification in `scripts/sign-windows.ps1` and `.github/workflows/release.yml`.

## Recommended Options to Remove SmartScreen Completely

### Option 1: Microsoft Azure Trusted Signing (Immediate SmartScreen Trust)
Azure Trusted Signing issues Microsoft-rooted short-lived Authenticode certificates that receive **immediate SmartScreen reputation** (no "Run anyway" popup from release #1).

Add these **GitHub Repository Secrets** (`Settings → Secrets and variables → Actions`):
- `AZURE_TENANT_ID`
- `AZURE_CLIENT_ID`
- `AZURE_CLIENT_SECRET`
- `AZURE_SIGNING_ENDPOINT` (e.g. `https://eus.codesigning.azure.net/`)
- `AZURE_SIGNING_ACCOUNT`
- `AZURE_SIGNING_PROFILE`

Once added, `.github/workflows/release.yml` automatically signs both `btype.exe` and every `.exe`/`.msi` installer via `scripts/sign-windows.ps1` and verifies them with `signtool verify /pa /v`.

### Option 2: SignPath Foundation (Free for Open-Source Projects)
Because Btype is open-source (MIT / Apache-2.0), you can apply for **free Authenticode code signing** through [SignPath Foundation](https://signpath.org/) (which signs GitHub Release artifacts directly and eliminates SmartScreen warnings).

### Option 3: PKCS#12 (`.pfx`) Authenticode Certificate (OV / EV)
If you hold a `.pfx` code-signing certificate from a public CA (DigiCert, Sectigo, SSL.com, Certum):

1. Base64-encode your `.pfx`:
   ```powershell
   [Convert]::ToBase64String([IO.File]::ReadAllBytes("cert.pfx")) | Set-Clipboard
   ```
2. Add these **GitHub Repository Secrets**:
   - `WINDOWS_CERTIFICATE_BASE64`
   - `WINDOWS_CERTIFICATE_PASSWORD`

The release workflow automatically signs all executables and installers with SHA-256 + RFC 3161 timestamping (`http://timestamp.digicert.com`), runs `signtool verify /pa /v`, and deletes the temporary `.pfx` file when done.

### Option 4: WinGet / Microsoft Store
Publishing Btype to **Windows Package Manager (`winget`)** or the **Microsoft Store** (where Microsoft signs MSIX packages directly) also avoids browser Mark-of-the-Web SmartScreen prompts completely.
