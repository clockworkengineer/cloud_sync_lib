!macro NSIS_HOOK_PREINSTALL
  ; Terminate any running cloud_sync_tauri or cloud_sync_daemon processes before replacing files
  nsExec::Exec 'cmd.exe /c taskkill /F /IM cloud_sync_tauri.exe /IM cloud_sync_daemon.exe'
  ; Clean up legacy AppData shortcut if it points to old location
  Delete "$DESKTOP\Cloud Sync.lnk"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Ensure desktop shortcut targets the freshly installed application
  SetOutPath "$INSTDIR"
  CreateShortcut "$DESKTOP\Cloud Sync.lnk" "$INSTDIR\cloud_sync_tauri.exe" "" "$INSTDIR\cloud_sync_tauri.exe" 0
!macroend
