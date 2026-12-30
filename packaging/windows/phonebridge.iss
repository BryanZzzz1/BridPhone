; Instalador de PhoneBridge para Windows (Inno Setup 6).
; Compilar desde la raíz del proyecto:
;   iscc /DVersion=0.6.0 packaging\windows\phonebridge.iss

#ifndef Version
  #define Version "0.0.0"
#endif

[Setup]
AppId={{6E0B5B1C-4B7E-4F6B-9C39-5F1F2C0E9A41}
AppName=PhoneBridge
AppVersion={#Version}
AppPublisher=PhoneBridge
AppPublisherURL=https://github.com/BryanZzzz1/BridPhone
DefaultDirName={autopf}\PhoneBridge
DefaultGroupName=PhoneBridge
DisableProgramGroupPage=yes
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\dist
OutputBaseFilename=PhoneBridge-{#Version}-setup
UninstallDisplayIcon={app}\phonebridge.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "firewall"; Description: "Permitir la conexión del teléfono en redes privadas (Firewall de Windows)"

[Files]
Source: "..\..\pc\target\release\phonebridge.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "LEEME.txt"; DestDir: "{app}"; Flags: ignoreversion
; Webcam virtual "PhoneBridge". Solo está si se compiló antes (lo hace GitHub Actions).
Source: "softcam.dll"; DestDir: "{app}"; Flags: ignoreversion regserver 64bit restartreplace uninsrestartdelete skipifsourcedoesntexist
Source: "softcam-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{group}\PhoneBridge"; Filename: "{app}\phonebridge.exe"
Name: "{autodesktop}\PhoneBridge"; Filename: "{app}\phonebridge.exe"; Tasks: desktopicon

[Run]
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=PhoneBridge"; Flags: runhidden; Tasks: firewall
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=PhoneBridge dir=in action=allow program=""{app}\phonebridge.exe"" profile=private enable=yes"; Flags: runhidden; Tasks: firewall
Filename: "https://vb-audio.com/Cable/"; Description: "Descargar VB-CABLE (altavoz y micrófono virtuales)"; Flags: postinstall shellexec skipifsilent unchecked
Filename: "https://github.com/nefarius/ViGEmBus/releases/latest"; Description: "Descargar ViGEmBus (necesario para usar mandos)"; Flags: postinstall shellexec skipifsilent unchecked
Filename: "{app}\phonebridge.exe"; Description: "{cm:LaunchProgram,PhoneBridge}"; Flags: postinstall nowait skipifsilent runasoriginaluser

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/f /im phonebridge.exe"; Flags: runhidden; RunOnceId: "stop"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=PhoneBridge"; Flags: runhidden; RunOnceId: "firewall"
Filename: "{sys}\reg.exe"; Parameters: "delete HKCU\Software\Microsoft\Windows\CurrentVersion\Run /v PhoneBridge /f"; Flags: runhidden; RunOnceId: "autostart"

[Code]
// Para actualizar hay que detener el servicio, que mantiene abierto el ejecutable.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im phonebridge.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := '';
end;
