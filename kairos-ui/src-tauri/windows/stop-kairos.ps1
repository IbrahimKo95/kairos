# Arrête Kairos avant que l'installateur remplace ou supprime ses fichiers : le moteur tourne
# même fenêtre fermée, et Windows refuse d'écrire sur un exécutable en marche.
# Lancé par les crochets NSIS (hooks.nsh), avec le dossier d'installation.
param(
  [Parameter(Mandatory = $true)][string]$InstallDir,
  # Canal IPC du moteur (`[ipc] name` dans kairos.toml) ; changé seulement pour les tests.
  [string]$Pipe = 'kairos'
)
$ErrorActionPreference = 'SilentlyContinue'
$dir = $InstallDir.TrimEnd('\') + '\'

# Seulement les processus de cette installation (pas une copie de développement).
function Get-Installed([string]$name) {
  Get-Process -Name $name | Where-Object { $_.Path -and $_.Path.StartsWith($dir, [StringComparison]::OrdinalIgnoreCase) }
}

# 1. L'interface d'abord : elle relancerait le moteur arrêté sans elle.
Get-Installed 'kairos-ui' | Stop-Process -Force

# 2. Le moteur, proprement : la partie en cours est finalisée, la session close.
$engine = @(Get-Installed 'kairosd')
if ($engine.Count -eq 0) { exit 0 }
$asked = $false
try {
  $stream = New-Object System.IO.Pipes.NamedPipeClientStream('.', $Pipe, [System.IO.Pipes.PipeDirection]::InOut)
  $stream.Connect(2000)
  $writer = New-Object System.IO.StreamWriter($stream)
  $writer.WriteLine('{"id":1,"method":"engine.shutdown"}')
  $writer.Flush()
  $null = (New-Object System.IO.StreamReader($stream)).ReadLine()
  $stream.Dispose()
  $asked = $true
} catch {}
# Le temps d'écrire la fin de la partie en cours, s'il a bien reçu la demande.
if ($asked) { $engine | Wait-Process -Timeout 20 }

# 3. Toujours là (canal renommé, moteur bloqué) : arrêt forcé.
Get-Installed 'kairosd' | Stop-Process -Force
Start-Sleep -Milliseconds 300
exit 0
