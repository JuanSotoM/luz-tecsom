; Instalador de Windows (Inno Setup 6). Por usuario: no pide permisos de administrador.
;   iscc /DVersion=0.1.0 /DBinario=..\..\target\release\luzly.exe luzly.iss
#ifndef Version
  #define Version "0.0.0"
#endif
#ifndef Binario
  #define Binario "..\..\target\release\luzly.exe"
#endif

[Setup]
AppId={{6E0C2B0B-6C1B-4B7E-9D55-3B8C3B1B7A41}
AppName=Luzly
AppVersion={#Version}
AppPublisher=Tecsom
DefaultDirName={autopf}\Luzly
DefaultGroupName=Luzly
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\dist
OutputBaseFilename=luzly-{#Version}-windows-x64
SetupIconFile=..\iconos\luzly.ico
UninstallDisplayIcon={app}\luzly.ico
CloseApplications=force
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[Files]
Source: "{#Binario}"; DestDir: "{app}"; DestName: "luzly.exe"; Flags: ignoreversion
Source: "..\iconos\luzly.ico"; DestDir: "{app}"

[Icons]
Name: "{group}\Luzly"; Filename: "{app}\luzly.exe"; IconFilename: "{app}\luzly.ico"

[Run]
Filename: "{app}\luzly.exe"; Description: "Abrir Luzly"; Flags: nowait postinstall

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/im luzly.exe /f"; Flags: runhidden; RunOnceId: "Cerrar"

[Registry]
; El inicio automático lo activa la propia aplicación; aquí solo se limpia al desinstalar.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "Luzly"; Flags: uninsdeletevalue dontcreatekey
