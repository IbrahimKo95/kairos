; Crochets de l'installateur Kairos (NSIS, appelés par le modèle de Tauri).
; Avant d'installer une mise à jour ou de désinstaller, Kairos et son moteur sont arrêtés : le
; moteur tourne même fenêtre fermée, et Windows refuse de remplacer un exécutable en marche.

; Dossier de ce fichier, figé à l'inclusion (dans une macro, `__FILEDIR__` serait celui du
; script qui l'utilise).
!define KAIROS_HOOKS_DIR "${__FILEDIR__}"

!macro KAIROS_STOP
  InitPluginsDir
  File "/oname=$PLUGINSDIR\stop-kairos.ps1" "${KAIROS_HOOKS_DIR}\stop-kairos.ps1"
  DetailPrint "Arrêt de Kairos…"
  nsExec::ExecToLog 'powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\stop-kairos.ps1" -InstallDir "$INSTDIR"'
  Pop $0
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro KAIROS_STOP
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro KAIROS_STOP
!macroend
