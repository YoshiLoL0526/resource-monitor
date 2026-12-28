; Instalador de Resource Monitor. Se compila con installer\build.ps1.

#ifndef Version
  #error Falta la versión: usa installer\build.ps1
#endif
; Se pueden cambiar con /D para probar sin tocar una instalación real.
#ifndef Id
  #define Id "A4D0B0C6-6E0B-4E3B-9C55-3B1D0E8F5A27"
#endif
#ifndef Name
  #define Name "Resource Monitor"
#endif
#ifndef RunName
  #define RunName "ResourceMonitor"
#endif

#define Exe "resource-monitor.exe"
#define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"
#define ApprovedKey "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"

[Setup]
AppId={{{#Id}}
AppName={#Name}
AppVersion={#Version}
AppVerName={#Name} {#Version}
VersionInfoVersion={#Version}
; Por usuario: no pide permisos de administrador.
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#Name}
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#Exe}
OutputDir=..\target\installer
OutputBaseFilename=resource-monitor-{#Version}-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
; Solo en la primera instalación: al actualizar se respeta lo elegido en los ajustes.
Name: "autostart"; Description: "Iniciar con Windows"; Check: not IsUpgrade
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "..\target\release\{#Exe}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\{#Exe}"
Name: "{autodesktop}\{#Name}"; Filename: "{app}\{#Exe}"; Tasks: desktopicon

[Registry]
; Mismo formato que escribe src\autostart.rs.
Root: HKCU; Subkey: "{#RunKey}"; ValueType: string; ValueName: "{#RunName}"; ValueData: """{app}\{#Exe}"""; Tasks: autostart

[Run]
Filename: "{app}\{#Exe}"; Description: "{cm:LaunchProgram,{#Name}}"; Flags: nowait postinstall skipifsilent

[Code]
function IsUpgrade: Boolean;
begin
  Result := RegKeyExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{' + '{#Id}' + '}_is1');
end;

{ Cierra el widget para poder reemplazar o borrar su ejecutable. }
function QuitWidget: Boolean;
var
  Code: Integer;
  Path: String;
begin
  Path := ExpandConstant('{app}\{#Exe}');
  Result := not FileExists(Path)
    or (Exec(Path, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not QuitWidget then
    Result := 'No se pudo cerrar {#Name}. Ciérralo desde el icono de la bandeja y vuelve a intentarlo.';
end;

{ Quita el inicio automático solo si apunta a esta instalación. }
procedure RemoveAutostart;
var
  Value: String;
begin
  if RegQueryStringValue(HKCU, '{#RunKey}', '{#RunName}', Value)
    and (CompareText(Value, '"' + ExpandConstant('{app}\{#Exe}') + '"') = 0) then
  begin
    RegDeleteValue(HKCU, '{#RunKey}', '{#RunName}');
    RegDeleteValue(HKCU, '{#ApprovedKey}', '{#RunName}');
  end;
end;

{ Borra solo los archivos del programa; la carpeta, si queda vacía. }
procedure RemoveSettings;
var
  Dir: String;
begin
  Dir := ExpandConstant('{userappdata}\resource-monitor');
  DeleteFile(Dir + '\config.toml');
  DeleteFile(Dir + '\config.toml.bak');
  DeleteFile(Dir + '\state.toml');
  RemoveDir(Dir);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if Step = usUninstall then
  begin
    QuitWidget;
    RemoveAutostart;
  end;
  { En modo silencioso se conserva la configuración. }
  if (Step = usPostUninstall)
    and DirExists(ExpandConstant('{userappdata}\resource-monitor'))
    and (SuppressibleMsgBox('¿Quieres borrar también tu configuración?', mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES) then
    RemoveSettings;
end;
