; Install folder safety and file-by-file removal.
; SPDX-License-Identifier: AGPL-3.0-or-later
;
; Nothing here may delete a folder recursively that the user chose: it can hold
; their own files. Shared with tests/fixes-installer.test.cjs, so only plain
; NSIS is used.
;
; Needs the defines UPN_EXE, UPN_UNINSTALLER and UPN_SUBDIR. The removal also
; needs the macros upnEachFile and upnEachDir written by build/after-pack.js,
; the installer UNINSTALLER_OUT_FILE.

!include "LogicLib.nsh"
!include "FileFunc.nsh"

; ---------------------------------------------------------------------------
; Installer: $INSTDIR must be new, empty or an installation of this app.
; ---------------------------------------------------------------------------
!macro upnInstallerFunctions
  ; Pushes "1" when $INSTDIR holds something that is not this app.
  Function UpnIsForeign
    Push $0
    Push $1
    Push $2
    StrCpy $2 "0"
    ${IfNot} ${FileExists} "$INSTDIR\${UPN_EXE}"
    ${OrIfNot} ${FileExists} "$INSTDIR\${UPN_UNINSTALLER}"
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

  ; Versions up to 2.1.1 delete their whole folder when they are uninstalled,
  ; which an update does first. Takes the old installation folder from the
  ; stack and gives it this version's uninstaller before that happens.
  Function UpnReplaceOldUninstaller
    Exch $0
    ${If} $0 != ""
    ${AndIf} ${FileExists} "$0\${UPN_UNINSTALLER}"
    ${AndIfNot} ${FileExists} "$0\resources\uninstall-manifest.txt"
      SetOverwrite try
      ClearErrors
      File "/oname=$0\${UPN_UNINSTALLER}" "${UNINSTALLER_OUT_FILE}"
      SetOverwrite on
      ${If} ${Errors}
        SetErrorLevel 2
        Abort "Can't replace $0\${UPN_UNINSTALLER}"
      ${EndIf}
    ${EndIf}
    Pop $0
  FunctionEnd
!macroend

; ---------------------------------------------------------------------------
; Uninstaller: remove the listed files, then the folders that are empty.
; ---------------------------------------------------------------------------
!macro upnCall FUNCTION NAME
  Push "${NAME}"
  Call ${FUNCTION}
!macroend
!macro upnCheckOp NAME
  !insertmacro upnCall un.upnCheck "${NAME}"
!macroend
!macro upnStashOp NAME
  !insertmacro upnCall un.upnStash "${NAME}"
!macroend
!macro upnRestoreOp NAME
  !insertmacro upnCall un.upnRestore "${NAME}"
!macroend
!macro upnDeleteOp NAME
  Delete "$INSTDIR\${NAME}"
!macroend
!macro upnRmDirOp NAME
  ; Python leaves compiled files next to the scripts it ran.
  Delete "$INSTDIR\${NAME}\__pycache__\*.pyc"
  RMDir "$INSTDIR\${NAME}\__pycache__"
  RMDir "$INSTDIR\${NAME}"
!macroend

!macro upnUninstallerFunctions
  Var upnBusy

  ; Sets $upnBusy when a file is in use, before anything has been changed.
  Function un.upnCheck
    Exch $0
    Push $1
    ${If} $0 != "${UPN_UNINSTALLER}"
    ${AndIf} ${FileExists} "$INSTDIR\$0"
      SetFileAttributes "$INSTDIR\$0" NORMAL
      System::Call 'kernel32::CreateFileW(w "$INSTDIR\$0", i 0xC0000000, i 0, p 0, i 3, i 0x80, p 0) p .r1'
      ${If} $1 = -1
        StrCpy $upnBusy "$INSTDIR\$0"
      ${Else}
        System::Call 'kernel32::CloseHandle(p r1)'
      ${EndIf}
    ${EndIf}
    Pop $1
    Pop $0
  FunctionEnd

  Function un.upnStash
    Exch $0
    Push $1
    ${If} $upnBusy == ""
    ${AndIf} $0 != "${UPN_UNINSTALLER}"
    ${AndIf} ${FileExists} "$INSTDIR\$0"
      ${GetParent} "$PLUGINSDIR\old-install\$0" $1
      CreateDirectory $1
      ClearErrors
      Rename "$INSTDIR\$0" "$PLUGINSDIR\old-install\$0"
      ${If} ${Errors}
        StrCpy $upnBusy "$INSTDIR\$0"
      ${EndIf}
    ${EndIf}
    Pop $1
    Pop $0
  FunctionEnd

  Function un.upnRestore
    Exch $0
    ${If} ${FileExists} "$PLUGINSDIR\old-install\$0"
      Rename "$PLUGINSDIR\old-install\$0" "$INSTDIR\$0"
    ${EndIf}
    Pop $0
  FunctionEnd
!macroend

; During an update a file in use must leave the old version complete.
!macro upnRemoveForUpdate
  InitPluginsDir
  StrCpy $upnBusy ""
  !insertmacro upnEachFile upnCheckOp
  ${If} $upnBusy == ""
    !insertmacro upnEachFile upnStashOp
    ${If} $upnBusy != ""
      !insertmacro upnEachFile upnRestoreOp
    ${EndIf}
  ${EndIf}
  ${If} $upnBusy != ""
    DetailPrint "File is busy, aborting: $upnBusy"
    SetErrorLevel 2
    Abort "Can't replace $upnBusy"
  ${EndIf}
!macroend

!macro upnRemoveAll
  !insertmacro upnEachFile upnDeleteOp
!macroend

!macro upnRemoveFolders
  ; Move out of $INSTDIR so it can be removed.
  SetOutPath $TEMP
  ; The optional AI backend: created by setup.ps1, never by the user.
  ${If} ${FileExists} "$INSTDIR\resources\native\.venv\pyvenv.cfg"
    RMDir /r "$INSTDIR\resources\native\.venv"
  ${EndIf}
  !insertmacro upnEachDir upnRmDirOp
  RMDir "$INSTDIR"
!macroend
