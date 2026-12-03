; Inno Setup script for SketchLoads. Built by the GitHub workflow:
;   ISCC.exe /DAppVersion=0.12.0 installer\sketchloads.iss
; (the workflow passes the version from crates/sketchloads/Cargo.toml; the default below is for a manual build)
#ifndef AppVersion
  #define AppVersion "0.12.0"
#endif

[Setup]
AppId={{E38411C6-7360-44B8-974F-A2D87F9C5BFE}
AppName=SketchLoads
AppVersion={#AppVersion}
AppVerName=SketchLoads {#AppVersion}
AppPublisher=Mohamed Mustafa
DefaultDirName={autopf}\SketchLoads
DefaultGroupName=SketchLoads
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputBaseFilename=SketchLoads-Setup-{#AppVersion}
SetupIconFile=..\assets\sketchloads.ico
UninstallDisplayIcon={app}\SketchLoads.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesAssociations=yes
; Upgrades: close a running SketchLoads instead of failing to replace its files
CloseApplications=yes
CloseApplicationsFilter=*.exe,*.dll
RestartApplications=no
SetupMutex=SketchLoadsSetup

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"
Name: "assoc"; Description: "Open .sketchloads project files with SketchLoads"; GroupDescription: "Files:"

[Files]
Source: "..\dist\SketchLoads.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\pdfium.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\PDFIUM-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\SketchLoads"; Filename: "{app}\SketchLoads.exe"
Name: "{autodesktop}\SketchLoads"; Filename: "{app}\SketchLoads.exe"; Tasks: desktopicon

[Registry]
Root: HKA; Subkey: "Software\Classes\.sketchloads"; ValueType: string; ValueName: ""; ValueData: "SketchLoads.Project"; Flags: uninsdeletevalue; Tasks: assoc
Root: HKA; Subkey: "Software\Classes\SketchLoads.Project"; ValueType: string; ValueName: ""; ValueData: "SketchLoads project"; Flags: uninsdeletekey; Tasks: assoc
Root: HKA; Subkey: "Software\Classes\SketchLoads.Project\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\SketchLoads.exe,0"; Tasks: assoc
Root: HKA; Subkey: "Software\Classes\SketchLoads.Project\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\SketchLoads.exe"" ""%1"""; Tasks: assoc

[Run]
Filename: "{app}\SketchLoads.exe"; Description: "Start SketchLoads"; Flags: nowait postinstall skipifsilent
