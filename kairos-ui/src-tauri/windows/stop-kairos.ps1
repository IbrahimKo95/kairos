# Arrête Kairos avant que l'installateur remplace ou supprime ses fichiers : le moteur tourne
# même fenêtre fermée, et Windows refuse d'écrire sur un exécutable en marche.
# Lancé par les crochets NSIS (hooks.nsh), avec le dossier d'installation.
#
# L'installateur est un programme 32 bits : ce script peut tourner dans le PowerShell 32 bits.
# Là, `Get-Process` ne donne pas le chemin d'un processus 64 bits ; on le lit donc par CIM
# (`Win32_Process.ExecutablePath`), qui le donne dans les deux cas.
param(
  [Parameter(Mandatory = $true)][string]$InstallDir,
  # Canal IPC du moteur (`[ipc] name` dans kairos.toml) ; changé seulement pour les tests.
  [string]$Pipe = 'kairos'
)
$ErrorActionPreference = 'SilentlyContinue'
$dir = $InstallDir.TrimEnd('\') + '\'

# Identifiants des processus de cette installation seulement (pas une copie de développement).
function Get-Installed([string]$name) {
  @(Get-CimInstance Win32_Process -Filter "Name='$name.exe'" |
    Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($dir, [StringComparison]::OrdinalIgnoreCase) } |
    ForEach-Object { [int]$_.ProcessId })
}

function Stop-Installed([string]$name) {
  foreach ($id in Get-Installed $name) { Stop-Process -Id $id -Force }
}

Write-Output "Kairos : arrêt dans $dir"

# 1. L'interface d'abord : elle relancerait le moteur arrêté sans elle.
Stop-Installed 'kairos-ui'

# 2. Le moteur, proprement : la partie en cours est finalisée, la session close.
$engine = Get-Installed 'kairosd'
if ($engine.Count -eq 0) {
  Write-Output 'Kairos : moteur déjà arrêté'
  exit 0
}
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
if ($asked) {
  Write-Output 'Kairos : arrêt demandé au moteur'
  Wait-Process -Id $engine -Timeout 20
}

# 3. Toujours là (canal renommé, moteur bloqué) : arrêt forcé.
if ((Get-Installed 'kairosd').Count -gt 0) {
  Write-Output 'Kairos : arrêt forcé du moteur'
  Stop-Installed 'kairosd'
}
# Windows libère le fichier un court instant après la fin du processus.
for ($i = 0; $i -lt 20 -and (Get-Installed 'kairosd').Count -gt 0; $i++) { Start-Sleep -Milliseconds 250 }
Start-Sleep -Milliseconds 300
exit 0
