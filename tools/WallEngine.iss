#define AppVer GetFileProductVersion(Bin + "\wallengine.exe")
#define VideoHash "0cdea144d82472c0fa7b74e6184d30cbea123d2bcad9f4f8dec9bded4fccb62a"

[Setup]
AppId=WallEngine.Desktop
AppName=WallEngine
AppVersion={#AppVer}
AppPublisher=ShreyazNeu
AppPublisherURL=https://github.com/ShreyazNeu/WallEngine
DefaultDirName={localappdata}\Programs\WallEngine\App
PrivilegesRequired=lowest
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0.26100
DisableDirPage=yes
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\WallEngine.exe
SetupIconFile={#Icon}
OutputBaseFilename=WallEngine Setup
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
CloseApplications=no
RestartApplications=no

[Files]
Source: "{#Bin}\wallengine.exe"; DestDir: "{app}"; DestName: "WallEngine.exe"; Flags: ignoreversion
Source: "{#Bin}\wallengine-host.exe"; DestDir: "{app}"; DestName: "WallEngine.Host.exe"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"
Source: "..\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"
Source: "..\settings\assets\*-OFL.txt"; DestDir: "{app}\licenses"
Source: "..\examples\Tide\project.json"; DestDir: "{app}\examples\Tide"
Source: "..\examples\Tide\tide.hlsl"; DestDir: "{app}\examples\Tide"
Source: "..\examples\Tide\palette.hlsli"; DestDir: "{app}\examples\Tide"
#ifdef LocalVideo
Source: "{#LocalVideo}"; DestDir: "{app}"; DestName: "libmpv-2.dll"; Flags: ignoreversion
#else
Source: "{tmp}\libmpv-2.dll"; DestDir: "{app}"; ExternalSize: 123267584; Hash: "{#VideoHash}"; Flags: external ignoreversion
#endif

[Icons]
Name: "{userdesktop}\WallEngine"; Filename: "{app}\WallEngine.exe"; WorkingDir: "{app}"
Name: "{userprograms}\WallEngine"; Filename: "{app}\WallEngine.exe"; WorkingDir: "{app}"

[Run]
Filename: "{app}\WallEngine.Host.exe"; Parameters: "--sync-startup"; Flags: runhidden waituntilterminated
Filename: "{app}\WallEngine.exe"; Description: "Open WallEngine"; Flags: postinstall nowait skipifsilent

[UninstallRun]
Filename: "{app}\WallEngine.Host.exe"; Parameters: "--remove-startup"; Flags: runhidden waituntilterminated skipifdoesntexist; RunOnceId: "Startup"

[Code]
const
  CloseMessage = 'Exit WallEngine from the tray or press Ctrl+Alt+Q, then try again.';

function HostRunning: Boolean;
var
  Path: String;
  Stream: TFileStream;
begin
  Path := ExpandConstant('{localappdata}\WallEngine\host.lock');
  Result := False;
  if not FileExists(Path) then exit;
  try
    Stream := TFileStream.Create(Path, fmOpenRead or fmShareDenyNone);
    Stream.Free;
  except
    Result := True;
  end;
end;

function InitializeUninstall: Boolean;
begin
  Result := not HostRunning;
  if not Result then SuppressibleMsgBox(CloseMessage, mbError, MB_OK, IDOK);
end;

#ifndef LocalVideo
var
  Video: TDownloadWizardPage;

procedure InitializeWizard;
begin
  Video := CreateDownloadPage('Installing video support', 'Downloading and verifying libmpv from GitHub...', nil);
  Video.ShowBaseNameInsteadOfUrl := True;
end;
#endif

function PrepareToInstall(var NeedsRestart: Boolean): String;
#ifndef LocalVideo
var
  Code: Integer;
#endif
begin
  Result := CloseMessage;
  if HostRunning then exit;
#ifndef LocalVideo
  Video.Clear;
  Video.Add('https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/mpv-dev-x86_64-20261210-git-afd386480c.7z',
            'mpv.7z', '9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5');
  Video.Show;
  try
    try
      Video.Download;
      Result := 'Could not unpack or verify video support. Retry setup.';
      if not Exec(ExpandConstant('{sys}\tar.exe'), '-xf mpv.7z libmpv-2.dll',
                  ExpandConstant('{tmp}'), SW_HIDE, ewWaitUntilTerminated, Code) then exit;
      if Code <> 0 then exit;
      if Lowercase(GetSHA256OfFile(ExpandConstant('{tmp}\libmpv-2.dll'))) <> '{#VideoHash}' then exit;
    except
      Result := 'Video setup failed. Check your internet connection and retry. ' + GetExceptionMessage;
      exit;
    end;
  finally
    Video.Hide;
  end;
#endif
  if not HostRunning then Result := '';
end;
