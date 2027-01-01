; The desktop player keeps the program open, so it has to stop before files can be replaced or removed.
!macro NSIS_HOOK_PREINSTALL
  IfFileExists "$INSTDIR\slapfold.exe" 0 +2
    ExecWait '"$INSTDIR\slapfold.exe" --stop'
!macroend

; "Make a folder sticker" in the menu for pictures.
!macro SLAPFOLD_MENU KIND
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\${KIND}\shell\Slapfold" "" "Make a folder sticker"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\${KIND}\shell\Slapfold" "Icon" '"$INSTDIR\slapfold.exe"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\${KIND}\shell\Slapfold" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\${KIND}\shell\Slapfold\command" "" '"$INSTDIR\slapfold.exe" "%1"'
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro SLAPFOLD_MENU "image"
  !insertmacro SLAPFOLD_MENU ".svg"
  !insertmacro SLAPFOLD_MENU ".avif"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ExecWait '"$INSTDIR\slapfold.exe" --stop'
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Slapfold"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\image\shell\Slapfold"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.svg\shell\Slapfold"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.avif\shell\Slapfold"
!macroend
