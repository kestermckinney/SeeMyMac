#ifndef AppVersion
  #error AppVersion must be supplied
#endif
; One installer for every Windows PC: it carries the ARM64, x64 and 32-bit x86 builds and
; installs the one that suits the processor.
#ifndef BinaryArm64
  #error BinaryArm64 (the aarch64-pc-windows-msvc see_my_mac.exe) must be supplied
#endif
#ifndef BinaryX64
  #error BinaryX64 (the x86_64-pc-windows-msvc see_my_mac.exe) must be supplied
#endif
#ifndef BinaryX86
  #error BinaryX86 (the i686-pc-windows-msvc see_my_mac.exe) must be supplied
#endif
#ifndef BuildSuffix
  #define BuildSuffix ""
#endif

[Setup]
AppId={{D1F1A5A8-5F16-4F62-A8FA-5EBACDC8A140}
AppName=SeeMyMac
AppVersion={#AppVersion}
DefaultDirName={autopf}\SeeMyMac
DefaultGroupName=SeeMyMac
PrivilegesRequired=lowest
OutputDir=..\..\target\installers
OutputBaseFilename=SeeMyMac-{#AppVersion}{#BuildSuffix}-setup
SetupIconFile=..\..\assets\icons\seemac.ico
UninstallDisplayIcon={app}\see_my_mac.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
; Branding in SeeMyMac's colours (regenerate with packaging/art/render.sh). Setup picks the size
; that best fits the display scaling.
WizardImageFile=wizard-100.bmp,wizard-150.bmp,wizard-200.bmp
WizardSmallImageFile=wizard-small-100.bmp,wizard-small-150.bmp,wizard-small-200.bmp
; Shown before installing; the user must accept it to continue.
LicenseFile=..\..\LICENSE
; x86compatible: any PC that runs x86 programs (x86, x64 and ARM64 Windows).
ArchitecturesAllowed=x86compatible
; The ARM64 and x64 builds install in 64-bit mode. With PrivilegesRequired=lowest the folder
; ({userpf}) and uninstall entry (HKCU) are the same in both modes, so an x64 install replaces an
; earlier x86 one in place.
ArchitecturesInstallIn64BitMode=x64compatible

[Files]
Source: "{#BinaryArm64}"; DestDir: "{app}"; DestName: "see_my_mac.exe"; Check: IsArm64; Flags: ignoreversion
; IsX64OS is false on ARM64 Windows, which can also run x64 programs but gets its native build.
Source: "{#BinaryX64}"; DestDir: "{app}"; DestName: "see_my_mac.exe"; Check: IsX64OS; Flags: ignoreversion
Source: "{#BinaryX86}"; DestDir: "{app}"; DestName: "see_my_mac.exe"; Check: not IsArm64 and not IsX64OS; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[UninstallDelete]
; After an x64 upgrade over an x86 install the uninstall log is new (see PrepareToInstall), so it
; does not record creating the folder; remove it here once it is empty.
Type: dirifempty; Name: "{app}"

[Icons]
Name: "{autoprograms}\SeeMyMac"; Filename: "{app}\see_my_mac.exe"; IconFilename: "{app}\see_my_mac.exe"

[Run]
Filename: "{app}\see_my_mac.exe"; Description: "Launch SeeMyMac"; Flags: nowait postinstall skipifsilent
Filename: "{app}\see_my_mac.exe"; Flags: nowait; Check: ShouldRelaunch

[Code]
// The in-app updater runs this installer as: /VERYSILENT /relaunch=1 /waitpid=<its process id>.
// Setup waits for that process to exit (the program file is locked while it runs), installs over
// the existing copy in the user's profile (PrivilegesRequired=lowest, so no elevation prompt),
// and starts SeeMyMac again.
function OpenProcess(dwDesiredAccess: DWORD; bInheritHandle: BOOL; dwProcessId: DWORD): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function WaitForSingleObject(hHandle: THandle; dwMilliseconds: DWORD): DWORD;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(hObject: THandle): BOOL;
  external 'CloseHandle@kernel32.dll stdcall';

function InitializeSetup(): Boolean;
var
  Pid: Integer;
  Handle: THandle;
begin
  Result := True;
  Pid := StrToIntDef(ExpandConstant('{param:waitpid|0}'), 0);
  if Pid > 0 then
  begin
    Handle := OpenProcess($00100000, False, Pid); // SYNCHRONIZE
    if Handle <> 0 then
    begin
      WaitForSingleObject(Handle, 30000);
      CloseHandle(Handle);
    end;
  end;
end;

function GetBinaryType(lpApplicationName: String; var lpBinaryType: DWORD): Boolean;
  external 'GetBinaryTypeW@kernel32.dll stdcall';

// A 64-bit install cannot append to the uninstall log of a 32-bit one (an x64 upgrade over an
// earlier x86 install) and would add a second uninstaller, unins001, leaving the first behind when
// uninstalling. Every version installs the same files, so remove the old uninstaller and start afresh.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Exe: String;
  Kind: DWORD;
begin
  Result := '';
  Exe := ExpandConstant('{app}\see_my_mac.exe');
  if Is64BitInstallMode and FileExists(Exe) and GetBinaryType(Exe, Kind) and (Kind = 0) then // SCS_32BIT_BINARY
  begin
    Log('Replacing a 32-bit install: removing its uninstaller so the 64-bit install starts a new log.');
    DeleteFile(ExpandConstant('{app}\unins000.exe'));
    DeleteFile(ExpandConstant('{app}\unins000.dat'));
  end;
end;

function ShouldRelaunch(): Boolean;
begin
  Result := ExpandConstant('{param:relaunch|0}') = '1';
end;
