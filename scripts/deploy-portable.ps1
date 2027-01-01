param(
    [string]$TargetDir = "E:\DriveShelf",
    [switch]$SkipBuild,
    [switch]$NoLaunch
)

$ErrorActionPreference = "Stop"

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
$GuiSrc = Join-Path $RepoRoot "src-tauri\target\release\driveshelf.exe"
$McpSrc = Join-Path $RepoRoot "src-tauri\target\release\driveshelf-mcp.exe"
$GuiDst = Join-Path $TargetDir "DriveShelf.exe"
$McpDir = Join-Path $TargetDir "tools"
$McpDst = Join-Path $McpDir "driveshelf-mcp.exe"

if (-not (Test-Path $TargetDir)) {
    throw "Target directory not found: $TargetDir"
}

if (-not $SkipBuild) {
    Write-Host "[1/5] Loading MSVC environment and building DriveShelf.exe + driveshelf-mcp.exe..."
    Push-Location $RepoRoot
    try {
        $vcvars = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
        if (Test-Path $vcvars) {
            cmd /c "call `"$vcvars`" && pnpm tauri build --no-bundle && cargo build --release --manifest-path src-tauri\Cargo.toml --bin driveshelf-mcp"
        } else {
            pnpm tauri build --no-bundle
            if ($LASTEXITCODE -ne 0) { throw "pnpm tauri build failed" }
            cargo build --release --manifest-path src-tauri\Cargo.toml --bin driveshelf-mcp
        }
        if ($LASTEXITCODE -ne 0) {
            throw "Release build failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
}

if (-not (Test-Path $GuiSrc)) { throw "Missing built GUI exe: $GuiSrc" }
if (-not (Test-Path $McpSrc)) { throw "Missing built MCP exe: $McpSrc" }

Write-Host "[2/5] Stopping running DriveShelf processes (if any)..."
Get-Process -Name "DriveShelf","driveshelf","driveshelf-mcp" -ErrorAction SilentlyContinue | ForEach-Object {
    Write-Host "  Stopping PID $($_.Id) ($($_.ProcessName))"
    Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue
}
Start-Sleep -Milliseconds 600

Write-Host "[3/5] Syncing binaries only (data\ and portable.flag are NEVER touched)..."
New-Item -ItemType Directory -Path $McpDir -Force | Out-Null
Copy-Item -Path $GuiSrc -Destination $GuiDst -Force
Copy-Item -Path $McpSrc -Destination $McpDst -Force

Write-Host "[4/5] Verifying SHA-256 checksums..."
$pairs = @(
    @{ Name = "DriveShelf.exe"; Src = $GuiSrc; Dst = $GuiDst },
    @{ Name = "driveshelf-mcp.exe"; Src = $McpSrc; Dst = $McpDst }
)
foreach ($p in $pairs) {
    $hSrc = (Get-FileHash -Path $p.Src -Algorithm SHA256).Hash
    $hDst = (Get-FileHash -Path $p.Dst -Algorithm SHA256).Hash
    $len = (Get-Item $p.Dst).Length
    $ok = ($hSrc -eq $hDst)
    Write-Host "  $($p.Name): size=$len MATCH=$ok sha256=$hDst"
    if (-not $ok) {
        throw "SHA-256 mismatch for $($p.Name)!"
    }
}

if (-not $NoLaunch) {
    Write-Host "[5/5] Launching $GuiDst..."
    Start-Process -FilePath $GuiDst -WorkingDirectory $TargetDir | Out-Null
} else {
    Write-Host "[5/5] Skipping launch (-NoLaunch specified)."
}

Write-Host "Deploy completed successfully."
