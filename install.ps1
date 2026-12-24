param([string]$Version = "v0.8.7")
$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
$installDir = Join-Path $env:LOCALAPPDATA "vix"
$profileDir = Join-Path $env:USERPROFILE ".vix-claude-profile"
New-Item -ItemType Directory -Force -Path $installDir, $profileDir | Out-Null
$binPath = Join-Path $installDir "vix.exe"
$base = "https://github" + ".com"
$relPath = "/assumcaonerd/vix/releases/download/" + $Version + "/vix-windows-x86_64.exe"
$url = $base + $relPath
$installed = $false
try {
  Write-Host "Baixando Vix $Version para $binPath..."
  Invoke-WebRequest -Uri $url -OutFile $binPath -UseBasicParsing
  if ((Test-Path $binPath) -and ((Get-Item $binPath).Length -gt 0)) { $installed = $true }
} catch {
  Write-Warning "Download da release falhou ($($_.Exception.Message)). Tentando compilacao local com Cargo..."
}
if (-not $installed) {
  if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "Nao foi possivel baixar a release nem encontrar o cargo instalado."
  }
  Push-Location $repoRoot
  try {
    cargo build --release -p cli
    if ($LASTEXITCODE -ne 0) { throw "cargo build falhou." }
    $targetRoot = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repoRoot "target" }
    $built = Join-Path $targetRoot "release\vix.exe"
    Copy-Item -Path $built -Destination $binPath -Force
  } finally {
    Pop-Location
  }
}
$claudeDir = Join-Path $env:APPDATA "Claude"
New-Item -ItemType Directory -Force -Path $claudeDir | Out-Null
$cfgPath = Join-Path $claudeDir "claude_desktop_config.json"
if (Test-Path $cfgPath) {
  $cfg = Get-Content -Raw -Encoding UTF8 $cfgPath | ConvertFrom-Json
} else {
  $cfg = [pscustomobject]@{}
}
if (-not $cfg.PSObject.Properties["mcpServers"]) {
  $cfg | Add-Member -NotePropertyName mcpServers -NotePropertyValue ([pscustomobject]@{})
}
$entry = [pscustomobject]@{ command = $binPath; args = @("--profile", $profileDir, "mcp") }
$cfg.mcpServers | Add-Member -NotePropertyName vix -NotePropertyValue $entry -Force
$cfg | ConvertTo-Json -Depth 10 | Set-Content -Encoding UTF8 $cfgPath
if (Get-Command claude -ErrorAction SilentlyContinue) {
  claude mcp add --scope user vix -- $binPath --profile $profileDir mcp
}
Write-Host "Pronto! Binario em $binPath e perfil em $profileDir."
