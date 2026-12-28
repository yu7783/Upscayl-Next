; What Setup of version 3 adds to the NSIS template of Tauri.
; SPDX-License-Identifier: AGPL-3.0-only
;
; Tauri writes its files without a backup and knows nothing of version 2. This
; file adds: a safe install folder, a check for files in use before anything
; changes, a way back when writing fails, the removal of the files of version 2
; (only those a list names) and of its registry keys.
;
; Shared with scripts/test-nsis.ps1, so nothing here may use a define of the
; template outside of a macro. UpnInstallerFunctions needs UPN_EXE, UPN_SUBDIR
; and UPN_LEGACY_LIST, and ${StrLoc} declared.

!include "LogicLib.nsh"
!include "FileFunc.nsh"

; electron-builder's keys: UUIDv5 of the app id of version 2.
!define UPN_OLD_GUID "b0f6be7d-0c56-50f9-abcc-91b61de660a2"
!ifndef UPN_OLD_UNINSTALLER
  !define UPN_OLD_UNINSTALLER "Uninstall Upscayl-Next.exe"
!endif
!define UPN_BACKUP "$INSTDIR\.upn-setup-backup"
!define UPN_AI_SHORTCUT "$SMPROGRAMS\Upscayl-Next - Set up AI backend.lnk"

Var UpnList      ; the list of new files while it is written
Var UpnBusy      ; a file that could not be replaced, or empty
Var UpnStashed   ; 1 while old files are in the backup folder
Var UpnForceRun  ; 1 for --force-run of the updater of version 2

; The messages of this file in the four languages of Setup.
!macro UpnText VAR EN JA ZH KO
  ${If} $LANGUAGE == 1041
    StrCpy ${VAR} "${JA}"
  ${ElseIf} $LANGUAGE == 2052
    StrCpy ${VAR} "${ZH}"
  ${ElseIf} $LANGUAGE == 1042
    StrCpy ${VAR} "${KO}"
  ${Else}
    StrCpy ${VAR} "${EN}"
  ${EndIf}
!macroend

; Stops unless $INSTDIR ends up new, empty or an installation of this app.
!macro UpnRequireSafeDir
  Push $0
  Call UpnMakeSafeDir
  Pop $0
  ${If} $0 == "1"
    !insertmacro UpnText $0 "Setup only installs into a new or empty folder, or over an earlier installation of Upscayl-Next. This folder contains other files. Run Setup again and choose another folder:" "インストール先は、新しいフォルダー、空のフォルダー、または Upscayl-Next のインストール先に限ります。次のフォルダーには別のファイルがあります。セットアップをもう一度実行して、別のフォルダーを選んでください。" "安装程序只能安装到新文件夹、空文件夹或已安装 Upscayl-Next 的文件夹。下列文件夹包含其他文件。请重新运行安装程序并选择其他文件夹:" "새 폴더, 빈 폴더 또는 기존 Upscayl-Next 설치 폴더에만 설치할 수 있습니다. 다음 폴더에는 다른 파일이 있습니다. 설치 프로그램을 다시 실행하여 다른 폴더를 선택하세요."
    MessageBox MB_ICONSTOP|MB_OK "$0$\r$\n$\r$\n$INSTDIR" /SD IDOK
    SetErrorLevel 2
    Abort
  ${EndIf}
  Pop $0
!macroend

; One file that this version installs; written before anything is touched.
!macro UpnNew NAME
  FileWrite $UpnList "${NAME}$\r$\n"
!macroend

!macro UpnBeginList
  InitPluginsDir
  FileOpen $UpnList "$PLUGINSDIR\upn-new.txt" w
!macroend
!macro UpnEndList
  FileClose $UpnList
!macroend

!macro UpnForEach LIST FUNCTION
  StrCpy $R6 "${LIST}"
  GetFunctionAddress $R9 ${FUNCTION}
  Call UpnForEachLine
!macroend

!macro UpnInstallerFunctions
  ; Pushes "1" when $INSTDIR holds something that is not this app.
  Function UpnIsForeign
    Push $0
    Push $1
    Push $2
    StrCpy $2 "1"
    ${If} ${FileExists} "$INSTDIR\${UPN_EXE}"
      ${If} ${FileExists} "$INSTDIR\${UPN_OLD_UNINSTALLER}"
      ${OrIf} ${FileExists} "$INSTDIR\resources\upn-manifest.txt"
        StrCpy $2 "0"
      ${EndIf}
    ${EndIf}
    ${If} $2 == "1"
      StrCpy $2 "0"
      FindFirst $0 $1 "$INSTDIR\*.*"
      ${DoWhile} $1 != ""
        ${If} $1 != "."
        ${AndIf} $1 != ".."
          StrCpy $2 "1"
          ${ExitDo}
        ${EndIf}
        FindNext $0 $1
      ${Loop}
      FindClose $0
    ${EndIf}
    StrCpy $0 $2
    Pop $2
    Pop $1
    Exch $0
  FunctionEnd

  ; Appends the app's own subfolder to a foreign $INSTDIR. Pushes "1" when that
  ; one is foreign too.
  Function UpnMakeSafeDir
    Push $0
    Call UpnIsForeign
    Pop $0
    ${If} $0 == "1"
      StrCpy $0 $INSTDIR 1 -1
      ${If} $0 == "\"
        StrCpy $INSTDIR $INSTDIR -1
      ${EndIf}
      StrCpy $INSTDIR "$INSTDIR\${UPN_SUBDIR}"
      Call UpnIsForeign
      Pop $0
    ${EndIf}
    Exch $0
  FunctionEnd

  ; Calls the function at $R9 with each safe line of the file $R6 in $R8.
  Function UpnForEachLine
    ClearErrors
    FileOpen $R7 $R6 r
    ${If} ${Errors}
      Return
    ${EndIf}
    ${Do}
      ClearErrors
      FileRead $R7 $R8
      ${If} ${Errors}
        ${ExitDo}
      ${EndIf}
      ${Do}
        StrCpy $R5 $R8 1 -1
        ${If} $R5 != "$\r"
        ${AndIf} $R5 != "$\n"
          ${ExitDo}
        ${EndIf}
        StrCpy $R8 $R8 -1
      ${Loop}
      ; Nothing that could leave the folder.
      StrCpy $R5 $R8 1
      ${If} $R8 == ""
      ${OrIf} $R5 == "\"
      ${OrIf} $R5 == "/"
        ${Continue}
      ${EndIf}
      ${StrLoc} $R5 $R8 ".." ">"
      ${If} $R5 != ""
        ${Continue}
      ${EndIf}
      ${StrLoc} $R5 $R8 ":" ">"
      ${If} $R5 != ""
        ${Continue}
      ${EndIf}
      Call $R9
    ${Loop}
    FileClose $R7
  FunctionEnd

  ; A folder of the same name is not the file of the list.
  Function UpnCheckFile
    ${If} $UpnBusy == ""
    ${AndIf} ${FileExists} "$INSTDIR\$R8"
    ${AndIfNot} ${FileExists} "$INSTDIR\$R8\*.*"
      SetFileAttributes "$INSTDIR\$R8" NORMAL
      System::Call 'kernel32::CreateFileW(w "$INSTDIR\$R8", i 0xC0000000, i 0, p 0, i 3, i 0x80, p 0) p .R4'
      ${If} $R4 = -1
        StrCpy $UpnBusy "$INSTDIR\$R8"
      ${Else}
        System::Call 'kernel32::CloseHandle(p R4)'
      ${EndIf}
    ${EndIf}
  FunctionEnd

  Function UpnStashFile
    ${If} $UpnBusy == ""
    ${AndIf} ${FileExists} "$INSTDIR\$R8"
    ${AndIfNot} ${FileExists} "$INSTDIR\$R8\*.*"
      ${GetParent} "${UPN_BACKUP}\$R8" $R4
      CreateDirectory $R4
      ClearErrors
      Rename "$INSTDIR\$R8" "${UPN_BACKUP}\$R8"
      ${If} ${Errors}
        StrCpy $UpnBusy "$INSTDIR\$R8"
      ${EndIf}
    ${EndIf}
  FunctionEnd

  Function UpnRestoreFile
    ${If} ${FileExists} "${UPN_BACKUP}\$R8"
      Delete "$INSTDIR\$R8"
      Rename "${UPN_BACKUP}\$R8" "$INSTDIR\$R8"
    ${EndIf}
  FunctionEnd

  Function UpnDeleteFile
    Delete "$INSTDIR\$R8"
  FunctionEnd

  ; Remove the folders above the file that are now empty. RMDir without /r
  ; leaves a folder with anything in it.
  Function UpnPruneFile
    StrCpy $R4 $R8
    ${Do}
      ${GetParent} $R4 $R4
      ${If} $R4 == ""
        ${ExitDo}
      ${EndIf}
      RMDir "$INSTDIR\$R4"
    ${Loop}
  FunctionEnd

  ; Appends the file $R6 to the list of old files, if it exists.
  Function UpnAppendList
    ClearErrors
    FileOpen $R4 $R6 r
    ${IfNot} ${Errors}
      FileOpen $R3 "$PLUGINSDIR\upn-old.txt" a
      FileSeek $R3 0 END
      ${Do}
        ClearErrors
        FileRead $R4 $R5
        ${If} ${Errors}
          ${ExitDo}
        ${EndIf}
        FileWrite $R3 $R5
      ${Loop}
      FileWrite $R3 "$\r$\n"
      FileClose $R3
      FileClose $R4
    ${EndIf}
  FunctionEnd

  Function UpnCheckAll
    StrCpy $UpnBusy ""
    !insertmacro UpnForEach "$PLUGINSDIR\upn-new.txt" UpnCheckFile
    !insertmacro UpnForEach "$PLUGINSDIR\upn-old.txt" UpnCheckFile
    ; A running tool of the AI backend, which no list names.
    StrCpy $R8 "resources\native\.venv\Scripts\python.exe"
    Call UpnCheckFile
    StrCpy $R8 "resources\native\.venv\Scripts\pythonw.exe"
    Call UpnCheckFile
  FunctionEnd

  ; Before the first file is written: stop if one is in use, else move every
  ; file that will be replaced or removed into the backup folder.
  Function UpnPrepare
    Push $R3
    Push $R4
    Push $R5
    Push $R6
    Push $R7
    Push $R8
    Push $R9
    Delete "$PLUGINSDIR\upn-old.txt"
    ; 2.1.2 says what it installed; older Setup installs get the built-in list.
    ${If} ${FileExists} "$INSTDIR\resources\uninstall-manifest.txt"
      StrCpy $R6 "$INSTDIR\resources\uninstall-manifest.txt"
      Call UpnAppendList
    ${ElseIf} ${FileExists} "$INSTDIR\${UPN_OLD_UNINSTALLER}"
      File "/oname=$PLUGINSDIR\upn-legacy.txt" "${UPN_LEGACY_LIST}"
      StrCpy $R6 "$PLUGINSDIR\upn-legacy.txt"
      Call UpnAppendList
    ${EndIf}
    StrCpy $R6 "$INSTDIR\resources\upn-manifest.txt"
    Call UpnAppendList

    ; The updater starts Setup and then quits: give the app time to close.
    StrCpy $R2 10
    ${If} $UpdateMode = 1
      StrCpy $R2 60
    ${EndIf}
    ${Do}
      Call UpnCheckAll
      ${If} $UpnBusy == ""
        ${ExitDo}
      ${EndIf}
      IntOp $R2 $R2 - 1
      ${If} $R2 <= 0
        ${If} ${Silent}
        ${OrIf} $PassiveMode = 1
          ${ExitDo}
        ${EndIf}
        !insertmacro UpnText $R4 "Close Upscayl-Next, then try again. This file is in use:" "Upscayl-Next を終了してから、もう一度お試しください。このファイルは使用中です:" "请先关闭 Upscayl-Next 再重试。此文件正在使用中:" "Upscayl-Next를 종료한 후 다시 시도하세요. 이 파일은 사용 중입니다:"
        MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$R4$\r$\n$\r$\n$UpnBusy" IDRETRY +2
        ${ExitDo}
        StrCpy $R2 1
      ${EndIf}
      Sleep 500
    ${Loop}

    ${If} $UpnBusy == ""
      ; Left by a Setup that was killed; this one writes everything anew.
      RMDir /r "${UPN_BACKUP}"
      StrCpy $UpnStashed 1
      !insertmacro UpnForEach "$PLUGINSDIR\upn-new.txt" UpnStashFile
      !insertmacro UpnForEach "$PLUGINSDIR\upn-old.txt" UpnStashFile
      ${If} $UpnBusy != ""
        !insertmacro UpnForEach "$PLUGINSDIR\upn-new.txt" UpnRestoreFile
        !insertmacro UpnForEach "$PLUGINSDIR\upn-old.txt" UpnRestoreFile
        RMDir /r "${UPN_BACKUP}"
        StrCpy $UpnStashed 0
      ${EndIf}
    ${EndIf}
    Pop $R9
    Pop $R8
    Pop $R7
    Pop $R6
    Pop $R5
    Pop $R4
    Pop $R3
    ${If} $UpnBusy != ""
      DetailPrint "Can't replace $UpnBusy"
      SetErrorLevel 2
      Abort "Can't replace $UpnBusy"
    ${EndIf}
  FunctionEnd

  ; Put the old version back after writing the new one failed.
  Function UpnRollback
    ${If} $UpnStashed == 1
      StrCpy $UpnStashed 0
      ; Every old file is in the backup, so what is at these paths is ours.
      !insertmacro UpnForEach "$PLUGINSDIR\upn-new.txt" UpnDeleteFile
      !insertmacro UpnForEach "$PLUGINSDIR\upn-new.txt" UpnRestoreFile
      !insertmacro UpnForEach "$PLUGINSDIR\upn-old.txt" UpnRestoreFile
      !insertmacro UpnForEach "$PLUGINSDIR\upn-new.txt" UpnPruneFile
      RMDir /r "${UPN_BACKUP}"
    ${EndIf}
  FunctionEnd

  ; The new version is complete: what is left in the backup goes.
  Function UpnCommit
    ${If} $UpnStashed == 1
      StrCpy $UpnStashed 0
      RMDir /r "${UPN_BACKUP}"
      !insertmacro UpnForEach "$PLUGINSDIR\upn-old.txt" UpnPruneFile
    ${EndIf}
  FunctionEnd
!macroend

; Right after the last file: a file that could not be written rolls back.
!macro UpnCheckWritten
  ${If} ${Errors}
    Call UpnRollback
    SetErrorLevel 2
    Abort "Can't write the files of Upscayl-Next"
  ${EndIf}
!macroend

; The keys electron-builder wrote, only if they are of this very folder. Its
; uninstaller is never run.
!macro UpnDropOldKeys HIVE
  ReadRegStr $0 ${HIVE} "Software\${UPN_OLD_GUID}" "InstallLocation"
  ${If} $0 == $INSTDIR
    DeleteRegKey ${HIVE} "Software\${UPN_OLD_GUID}"
  ${EndIf}
  ReadRegStr $0 ${HIVE} "Software\Microsoft\Windows\CurrentVersion\Uninstall\${UPN_OLD_GUID}" "UninstallString"
  StrLen $1 '"$INSTDIR\'
  StrCpy $0 $0 $1
  ${If} $0 == '"$INSTDIR\'
    DeleteRegKey ${HIVE} "Software\Microsoft\Windows\CurrentVersion\Uninstall\${UPN_OLD_GUID}"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  Call UpnCommit
  Push $0
  Push $1
  !insertmacro UpnDropOldKeys HKLM
  !insertmacro UpnDropOldKeys HKCU
  ${If} ${FileExists} "$INSTDIR\resources\native\setup-launcher.ps1"
    ; $SYSDIR is spelled System32 even in this 32-bit program; Windows resolves
    ; it to the 64-bit PowerShell. It runs as whoever clicks the shortcut.
    CreateShortcut "${UPN_AI_SHORTCUT}" "$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" \
      '-NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\resources\native\setup-launcher.ps1"' \
      "$INSTDIR\${MAINBINARYNAME}.exe" 0
  ${EndIf}
  Pop $1
  Pop $0
!macroend

; After Tauri removed its own files. An update keeps all of this.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    Delete "${UPN_AI_SHORTCUT}"
    ; The entries in the Explorer menu (crates/upn-core/src/tools/explorer.rs).
    DeleteRegKey HKCU "Software\Classes\Directory\shell\UpscaylNext"
    StrCpy $0 0
    ${Do}
      EnumRegKey $1 HKCU "Software\Classes\SystemFileAssociations" $0
      ${If} $1 == ""
        ${ExitDo}
      ${EndIf}
      DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\$1\shell\UpscaylNext"
      IntOp $0 $0 + 1
    ${Loop}
    ; Made by Python and by the backend setup, never by the user.
    Delete "$INSTDIR\resources\native\upscayl_native\__pycache__\*.pyc"
    RMDir "$INSTDIR\resources\native\upscayl_native\__pycache__"
    RMDir "$INSTDIR\resources\native\upscayl_native"
    ${If} ${FileExists} "$INSTDIR\resources\native\.venv\pyvenv.cfg"
      RMDir /r "$INSTDIR\resources\native\.venv"
    ${EndIf}
    RMDir /r "${UPN_BACKUP}"
    RMDir "$INSTDIR\resources\native"
    RMDir "$INSTDIR\resources"
    RMDir "$INSTDIR"
  ${EndIf}
!macroend
