; Additions to the installer of Tauri.

; The uninstaller deletes the data folders if the user wants that. The stream keys are not in
; these folders, because Windows keeps them. The program knows which ones belong to it.
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --delete-stream-keys'
  ${EndIf}
!macroend

; The uninstaller speaks the language of the installation. If that is not stored, it asks for
; one in a window of its own. The pages of the installer store it, but a silent installation has
; none. MUI_LANGDLL_SAVELANGUAGE does nothing here, because the pages of the uninstaller are
; further up in the script.
!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr "${MUI_LANGDLL_REGISTRY_ROOT}" "${MUI_LANGDLL_REGISTRY_KEY}" "${MUI_LANGDLL_REGISTRY_VALUENAME}" $LANGUAGE
!macroend
