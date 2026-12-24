; Additions to the installer of Tauri.

; The uninstaller deletes the data folders if the user wants that. The stream keys are not in
; these folders, because Windows keeps them. The program knows which ones belong to it.
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --delete-stream-keys'
  ${EndIf}
!macroend
