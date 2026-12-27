; Updating without questions, used by installer.nsi.
;
; - A newer version installs over the old one. The page of Tauri that offers to
;   uninstall first is only shown for the same or an older version.
; - A copy installed by an MSI is removed right before the files are copied, so
;   that there are never two copies. The vault is not touched: it is in %APPDATA%.

; UpgradeCode of every RustRemote MSI. Must never change.
!define MSI_UPGRADE_CODE "{DBADC4FA-87C7-58BE-9DF3-2AE0C3EE74A0}"

; Product code of the installed MSI, empty if there is none, its version and folder
Var MsiProductCode
Var MsiVersion
Var MsiInstallDir

; Product code of the MSI that was removed last
Var MsiRemovedCode
Var MsiExitCode

; Languages of `bundle > windows > nsis > languages`
!macro UpgradeLangStrings
  LangString removingMsi ${LANG_ENGLISH} "Removing the previous version (MSI)..."
  LangString removingMsi ${LANG_TURKISH} "Önceki sürüm (MSI) kaldırılıyor..."
  LangString removingMsi ${LANG_GERMAN} "Die vorherige Version (MSI) wird entfernt..."
  LangString removingMsi ${LANG_SPANISH} "Quitando la versión anterior (MSI)..."
  LangString removingMsi ${LANG_FRENCH} "Suppression de la version précédente (MSI)..."
  LangString msiNotRemoved ${LANG_ENGLISH} "The previous version (MSI) could not be removed, so nothing was installed. Its removal needs the permission of an administrator. Error code:"
  LangString msiNotRemoved ${LANG_TURKISH} "Önceki sürüm (MSI) kaldırılamadı, bu yüzden yeni sürüm kurulmadı. Kaldırmak için yönetici izni gerekir. Hata kodu:"
  LangString msiNotRemoved ${LANG_GERMAN} "Die vorherige Version (MSI) konnte nicht entfernt werden, deshalb wurde nichts installiert. Zum Entfernen ist die Zustimmung eines Administrators nötig. Fehlercode:"
  LangString msiNotRemoved ${LANG_SPANISH} "No se pudo quitar la versión anterior (MSI), por eso no se instaló nada. Para quitarla hace falta el permiso de un administrador. Código de error:"
  LangString msiNotRemoved ${LANG_FRENCH} "La version précédente (MSI) n'a pas pu être supprimée, rien n'a donc été installé. Sa suppression demande l'autorisation d'un administrateur. Code d'erreur :"
!macroend

; The upgrade code finds the MSI of every language, also under an older name.
Function FindMsiInstall
  StrCpy $MsiProductCode ""
  StrCpy $MsiVersion ""
  StrCpy $MsiInstallDir ""
  System::Call 'msi::MsiEnumRelatedProductsW(w "${MSI_UPGRADE_CODE}", i 0, i 0, w .r1) i .r0'
  ${If} $0 <> 0
    Return
  ${EndIf}
  StrCpy $MsiProductCode $1
  System::Call 'msi::MsiGetProductInfoW(w "$MsiProductCode", w "VersionString", w .r1, *i ${NSIS_MAX_STRLEN}) i .r0'
  ${IfThen} $0 = 0 ${|} StrCpy $MsiVersion $1 ${|}
  System::Call 'msi::MsiGetProductInfoW(w "$MsiProductCode", w "InstallLocation", w .r1, *i ${NSIS_MAX_STRLEN}) i .r0'
  ${IfThen} $0 = 0 ${|} StrCpy $MsiInstallDir $1 ${|}
FunctionEnd

Function PageUpgrade
  Call FindMsiInstall
  ${If} $MsiVersion != ""
    nsis_tauri_utils::SemverCompare "${VERSION}" $MsiVersion
    Pop $VersionCompareResult
    ${If} $VersionCompareResult = -1
      Call PageReinstall
      Return
    ${EndIf}
  ${EndIf}

  ReadRegStr $ExistingVersion SHCTX "${UNINSTKEY}" "DisplayVersion"
  ${If} $ExistingVersion != ""
    nsis_tauri_utils::SemverCompare "${VERSION}" $ExistingVersion
    Pop $VersionCompareResult
    ${If} $VersionCompareResult <> 1
      Call PageReinstall
      Return
    ${EndIf}
  ${EndIf}

  Abort ; Skip the page
FunctionEnd

Function RemoveMsiInstall
  StrCpy $MsiRemovedCode ""
  find_msi:
  Call FindMsiInstall
  ${If} $MsiProductCode == ""
  ${OrIf} $MsiProductCode == $MsiRemovedCode
    Return
  ${EndIf}
  StrCpy $MsiRemovedCode $MsiProductCode

  ${If} $MsiInstallDir != ""
    !insertmacro CheckIfAppIsRunning "$MsiInstallDir\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  ${EndIf}

  DetailPrint "$(removingMsi)"
  ClearErrors
  ${If} ${Silent}
    ; Without a window Windows cannot ask for permission: needs an administrator.
    ExecWait '"$SYSDIR\msiexec.exe" /x $MsiProductCode /qn /norestart' $MsiExitCode
  ${Else}
    ExecWait '"$SYSDIR\msiexec.exe" /x $MsiProductCode /passive /norestart' $MsiExitCode
  ${EndIf}
  ${IfThen} ${Errors} ${|} StrCpy $MsiExitCode "msiexec" ${|}

  ; 1605: already gone, 3010: done, some files disappear at the next restart
  ${If} $MsiExitCode != 0
  ${AndIf} $MsiExitCode != 1605
  ${AndIf} $MsiExitCode != 3010
    ${If} ${Silent}
      !insertmacro WriteErrorToConsole "$(msiNotRemoved) $MsiExitCode$\n"
      SetErrorLevel 2
    ${Else}
      MessageBox MB_ICONSTOP "$(msiNotRemoved) $MsiExitCode"
    ${EndIf}
    Abort "$(msiNotRemoved) $MsiExitCode"
  ${EndIf}

  ; Tells the shortcut functions to make new shortcuts, those of the MSI are gone.
  StrCpy $WixUninstallKey "$MsiProductCode"
  Goto find_msi
FunctionEnd

; An update from inside the app starts the installer and then closes the app. Wait
; up to 30 seconds until its file is free, so that the app ends by itself.
Function WaitForApp
  ${If} $UpdateMode <> 1
  ${OrIfNot} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
    Return
  ${EndIf}
  StrCpy $1 0
  ${Do}
    ClearErrors
    ; Opened for writing, nothing is written.
    FileOpen $0 "$INSTDIR\${MAINBINARYNAME}.exe" a
    ${IfNot} ${Errors}
      FileClose $0
      ${ExitDo}
    ${EndIf}
    Sleep 250
    IntOp $1 $1 + 1
  ${LoopUntil} $1 >= 120
  ClearErrors
FunctionEnd
