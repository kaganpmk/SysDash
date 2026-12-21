; System Dashboard — kurulum betigi (Inno Setup 6)
;
; Varsayilan kurulum yeri: C:\Program Files (x86)\SystemDashboard
; Kullanici "Goz at" ile yeri degistirebilir (DisableDirPage=no).
; Kaldirici otomatik uretilir: unins000.exe (kurulum klasorunde).
;
; Derleme:
;   ISCC.exe /DMyAppVersion=2.0.3 installer\SystemDashboard.iss
; Cikti:
;   installer\out\SystemDashboardSetup.exe

#ifndef MyAppVersion
  #define MyAppVersion "0.0.0"
#endif

#define MyAppName "System Dashboard"
#define MyAppExeName "SystemDashboard.exe"
#define MyAppPublisher "Pamuk Tech"
#define MyAppURL "https://sysdash.alperpamuk.me"

[Setup]
AppId={{8F3C1A52-6B7E-4C2D-9E11-5A7D3B9C4E20}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}

; Varsayilan: **yalniz gecerli kullanici** — %LOCALAPPDATA%\Programs\SystemDashboard.
; Yonetici izni (UAC) istenmez. Kullanici "Gozat" ile yeri degistirebilir.
; Tum kullanicilar icin kurmak isteyen setup'i /ALLUSERS ile calistirir.
DefaultDirName={autopf32}\SystemDashboard
; Kullanici kurulum yerini degistirebilsin.
DisableDirPage=no
DisableProgramGroupPage=yes

; Varsayilan olarak yonetici izni ISTENMEZ: kullanici klasorune kurulur.
; /ALLUSERS ile calistirilirsa yukseltme istenir (Program Files).
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline

OutputDir=out
OutputBaseFilename=SystemDashboardSetup
SetupIconFile=..\agent\assets\app_icon.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}

Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0

; Uygulama acikken kurulum/guncelleme: kapatip devam et.
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "tr"; MessagesFile: "compiler:Languages\Turkish.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "Start {#MyAppName} when Windows starts"; GroupDescription: "Startup"

[Files]
Source: "..\agent\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Registry]
; Acilista baslat (tum kullanicilar). Uygulama kurulu oldugunu gorunce kendi
; HKCU kaydini yazmaz (bkz. install::ensure).
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; \
    ValueName: "SystemDashboard"; ValueData: """{app}\{#MyAppExeName}"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Kaldirmada kullanici ayarlari (%APPDATA%\SystemDashboard) korunur; isteyen
; elle siler. Burada yalniz kurulum klasorunun kalintilari temizlenir.
Type: filesandordirs; Name: "{app}\logs"
