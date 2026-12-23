param([string]$Version = "v0.6.0")
$ErrorActionPreference = "Stop"
$installDir = Join-Path $env:LOCALAPPDATA "vix"
$profileDir = Join-Path $env:USERPROFILE ".vix-claude-profile"
New-Item -ItemType Directory -Force -Path $installDir, $profileDir | Out-Null
$binPath = Join-Path $installDir "vix.exe"
$base = "https://github" + ".com"; $relPath = "/assumcaonerd/vix/releases/download/" + $Version + "/vix-windows-x86_64.exe"; $url = $base + $relPath
Write-Host "Baixando Vix $Version para $binPath..."
Invoke-WebRequest -Uri $url -OutFile $binPath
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
Write-Host "Pronto! Reinicie o Claude Desktop ou abra uma nova sessao do Claude Code."
