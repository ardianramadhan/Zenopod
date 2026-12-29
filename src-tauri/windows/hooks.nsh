; Hook installer NSIS Zenopod (Tauri). Pindah otomatis dari Zenopod versi Electron (0.14.0 ke bawah):
; versi lama dipasang di folder lain, jadi tanpa ini pengguna punya dua Zenopod dan autostart tetap
; membuka yang lama. Pembaruan otomatis versi Electron menjalankan installer ini diam-diam (/S).

; Kunci registry electron-builder (GUID tetap dari appId id.zenopod.app).
!define ZENOPOD_ELECTRON_KEY "Software\5ceb2097-4b65-5937-9eb5-35e2730e7bba"
!define ZENOPOD_RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"

!macro NSIS_HOOK_POSTINSTALL
  ReadRegStr $R0 HKCU "${ZENOPOD_ELECTRON_KEY}" "InstallLocation"
  ${If} $R0 != ""
  ${AndIf} ${FileExists} "$R0\Uninstall Zenopod.exe"
    ; Tutup versi lama (Electron + helper-nya) yang masih jalan dari folder lamanya saja.
    nsExec::Exec `powershell -NoProfile -Command "Get-Process Zenopod,ZenoBridge -ErrorAction SilentlyContinue | Where-Object { $$_.Path -like '$R0\*' } | Stop-Process -Force"`
    ; Ingat shortcut desktop & autostart sebelum versi lama dicopot.
    StrCpy $R1 "0"
    ${If} ${FileExists} "$DESKTOP\Zenopod.lnk"
      StrCpy $R1 "1"
    ${EndIf}
    ReadRegStr $R2 HKCU "${ZENOPOD_RUN_KEY}" "local.kapsul"
    ; _?= = jalan di tempat & ditunggu sampai selesai (data di %APPDATA%\kapsul tidak disentuh).
    ExecWait '"$R0\Uninstall Zenopod.exe" /S /currentuser _?=$R0'
    Delete "$R0\Uninstall Zenopod.exe"
    RMDir "$R0"
    DeleteRegKey HKCU "${ZENOPOD_ELECTRON_KEY}"
    ; Shortcut versi lama ikut terhapus: buat lagi ke versi baru.
    CreateShortcut "$SMPROGRAMS\Zenopod.lnk" "$INSTDIR\zenopod.exe"
    ${If} $R1 == "1"
      CreateShortcut "$DESKTOP\Zenopod.lnk" "$INSTDIR\zenopod.exe"
    ${EndIf}
    ${If} $R2 != ""
      WriteRegStr HKCU "${ZENOPOD_RUN_KEY}" "local.kapsul" '"$INSTDIR\zenopod.exe"'
    ${EndIf}
  ${EndIf}
  ; Dipasang diam-diam (pembaruan otomatis): langsung jalankan versi baru.
  ${If} ${Silent}
    Exec '"$INSTDIR\zenopod.exe"'
  ${EndIf}
!macroend
