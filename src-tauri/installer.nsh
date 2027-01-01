; The desktop player keeps the program open, so it has to stop before files can be replaced or removed.
!macro NSIS_HOOK_PREINSTALL
  IfFileExists "$INSTDIR\slapfold.exe" 0 +2
    ExecWait '"$INSTDIR\slapfold.exe" --stop'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ExecWait '"$INSTDIR\slapfold.exe" --stop'
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Slapfold"
!macroend
