; muse-status Inno Setup 安裝腳本
; 編譯前先建置 release：cargo build --release
; 編譯：ISCC.exe muse-status.iss（產出 dist\muse-status-setup-v<版號>.exe）
; 版號需與 Cargo.toml 同步（目前 0.2.0）。
#define AppVersion "0.2.0"
#define AppName "muse-status"

[Setup]
AppId={{7E3A9C1D-4B2F-4A6E-9D1C-2F8B5A0E7C44}
AppName={#AppName}
AppVersion={#AppVersion}
VersionInfoVersion=0.2.0.0
; 目前實際安裝位置（舊資料夾 Programs\muse-status 的檔案被防毒誤判鎖住，故沿用 muse-status-new）
DefaultDirName={localappdata}\Programs\muse-status-new
DisableProgramGroupPage=yes
DefaultGroupName=muse-status
PrivilegesRequired=lowest
OutputDir=dist
OutputBaseFilename=muse-status-setup-v{#AppVersion}
Compression=lzma2
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
WizardStyle=modern
UninstallDisplayName=muse-status

[Languages]
Name: "chinesetrad"; MessagesFile: "compiler:Languages\ChineseTraditional.isl"

[Tasks]
Name: "autostart"; Description: "開機時自動啟動 muse-status"; GroupDescription: "附加工作："

[Files]
Source: "target\release\muse-status.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\muse-status"; Filename: "{app}\muse-status.exe"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "muse-status"; ValueData: """{app}\muse-status.exe"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\muse-status.exe"; Description: "啟動 muse-status"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/IM muse-status.exe /F"; Flags: runhidden; RunOnceId: "KillTray"
