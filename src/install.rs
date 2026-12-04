//! Installing this program as the server (on the remote desktop computer) or as the client (on
//! the computer the scanner is plugged into). One program does both; the role only changes what
//! starts and how.
//!
//! Windows (one administrator prompt): the program is copied to `Program Files\ScanBridge`, a
//! Start menu entry is made for every user, and for the client it also starts with Windows for
//! every user and the firewall lets the server reach the client port on home and work networks.
//! ScanBridge is a Windows program; other systems only build it for development checks.

use std::path::PathBuf;
use std::process::Command;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Server,
    Client,
}

impl Role {
    pub fn parse(s: &str) -> Option<Role> {
        match s.to_ascii_lowercase().as_str() {
            "server" => Some(Role::Server),
            "client" => Some(Role::Client),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Role::Server => "server",
            Role::Client => "client",
        }
    }
}

const WINDOWS_SCRIPT: &str = r#"param([string]$SetupVersion='1,0,0,1',[string]$Action='install',[string]$Role='server',[string]$Source='',[int]$Port=47501,[string]$Log='',[string]$Plugin='',[string]$Ds32='',[string]$Ds64='')
$ErrorActionPreference = 'Stop'
function Say($t) { if ($Log) { Add-Content -Path $Log -Value $t } }
try {
  $dir = Join-Path $env:ProgramFiles 'ScanBridge'
  $exe = Join-Path $dir 'ScanBridge.exe'
  $menu = Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs'
  $run = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run'
  $addin = 'HKLM:\SOFTWARE\Microsoft\Terminal Server Client\Default\AddIns\ScanBridge'
  $aside = Join-Path $env:ProgramData 'ScanBridge\Other scanner drivers'
  $setup = 'HKLM:\SOFTWARE\Microsoft\Active Setup\Installed Components\ScanBridge'
  $dll = Join-Path $dir 'scanbridge_rdp.dll'
  $drivers = @(@((Join-Path $env:WINDIR 'twain_32\ScanBridge'), $Ds32), @((Join-Path $env:WINDIR 'twain_64\ScanBridge'), $Ds64))
  $shell = New-Object -ComObject WScript.Shell
  function Link($name, $arguments) {
    $l = $shell.CreateShortcut((Join-Path $menu ($name + '.lnk')))
    $l.TargetPath = $exe; $l.Arguments = $arguments; $l.WorkingDirectory = $dir; $l.Save()
  }
  if ($Action -eq 'install') {
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    Get-Process -Name 'ScanBridge' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Stop-Process -Force
    Start-Sleep -Milliseconds 300
    if ($Source -ne $exe) { Copy-Item -Force -Path $Source -Destination $exe }
    if ($Role -eq 'server') {
      Link 'ScanBridge' ''
      Say 'Installed the server.'
      # The scanner driver that programs such as Microsoft Access scan through (32- and 64-bit).
      $placed = 0
      foreach ($d in $drivers) {
        if ($d[1] -and (Test-Path $d[1])) {
          New-Item -ItemType Directory -Force -Path $d[0] | Out-Null
          try { Copy-Item -Force -Path $d[1] -Destination (Join-Path $d[0] 'ScanBridge.ds'); $placed++ } catch {
            if (Test-Path (Join-Path $d[0] 'ScanBridge.ds')) { $placed++; Say ('Kept the scanner driver in ' + $d[0] + ' (a program is using it).') }
          }
        }
      }
      if ($placed -gt 0) { Say 'Scanner driver installed.' }
      # Other scanner makers' drivers on this server (such as HP TWAIN) look for a scanner plugged
      # into the server itself, so they can never reach the scanners on users' PCs, yet programs
      # such as Access may open them by themselves. Move them aside (uninstall moves them back)
      # so programs only find ScanBridge.
      $moved = @(); $busy = @()
      foreach ($d in $drivers) {
        $root = Split-Path $d[0]
        $kind = Split-Path $root -Leaf
        if (-not (Test-Path $root)) { continue }
        $found = @()
        foreach ($f in @(Get-ChildItem -Path $root -Directory -ErrorAction SilentlyContinue)) {
          if ($f.FullName -ne $d[0] -and (Get-ChildItem -Path $f.FullName -Recurse -Filter '*.ds' -ErrorAction SilentlyContinue)) { $found += $f }
        }
        $found += @(Get-ChildItem -Path $root -File -Filter '*.ds' -ErrorAction SilentlyContinue)
        foreach ($f in $found) {
          $to = Join-Path (Join-Path $aside $kind) $f.Name
          if (Test-Path $to) { $to = $to + '.' + (Get-Date -Format 'yyyyMMddHHmmss') }
          try {
            New-Item -ItemType Directory -Force -Path (Split-Path $to) | Out-Null
            Move-Item -Path $f.FullName -Destination $to -ErrorAction Stop
            $moved += $f.BaseName
          } catch { $busy += $f.BaseName }
        }
      }
      $moved = @($moved | Sort-Object -Unique); $busy = @($busy | Sort-Object -Unique)
      if ($moved.Count -gt 0) { Say ('Set aside scanner drivers: ' + ($moved -join ', ')) }
      if ($busy.Count -gt 0) { Say ('Scanner drivers in use: ' + ($busy -join ', ')) }
      # ScanBridge as the scanner programs pick by themselves, for every user at their next
      # sign-in (Windows runs this once per user and version).
      try {
        New-Item -Force -Path $setup | Out-Null
        Set-ItemProperty -Path $setup -Name '(default)' -Value 'ScanBridge'
        Set-ItemProperty -Path $setup -Name 'StubPath' -Value ('"' + $exe + '" --default-scanner')
        Set-ItemProperty -Path $setup -Name 'Version' -Value $SetupVersion
      } catch {}
      # The hub that clients dialling in by themselves connect to (TCP 47800), running with
      # Windows for every user of this server.
      try {
        Unregister-ScheduledTask -TaskName 'ScanBridge hub' -Confirm:$false -ErrorAction SilentlyContinue
        $act = New-ScheduledTaskAction -Execute $exe -Argument '--hub' -WorkingDirectory $dir
        $trg = New-ScheduledTaskTrigger -AtStartup
        $who = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest
        $set = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
        Register-ScheduledTask -TaskName 'ScanBridge hub' -Action $act -Trigger $trg -Principal $who -Settings $set -Force | Out-Null
        Get-NetFirewallRule -DisplayName 'ScanBridge hub' -ErrorAction SilentlyContinue | Remove-NetFirewallRule
        New-NetFirewallRule -DisplayName 'ScanBridge hub' -Direction Inbound -Protocol TCP -LocalPort 47800 -Program $exe -Action Allow -Profile Domain,Private | Out-Null
        Start-ScheduledTask -TaskName 'ScanBridge hub'
        Say 'Scan server hub started (clients connect on port 47800).'
      } catch { Say ('The scan server hub was not set up: ' + $_.Exception.Message) }
      # Offer it as a RemoteApp (Windows App, Remote Desktop Web) in every session collection.
      try {
        Import-Module RemoteDesktop -ErrorAction Stop
        $cols = @(Get-RDSessionCollection -ErrorAction Stop)
        foreach ($c in $cols) {
          if (-not (Get-RDRemoteApp -CollectionName $c.CollectionName -Alias 'ScanBridge' -ErrorAction SilentlyContinue)) {
            New-RDRemoteApp -CollectionName $c.CollectionName -Alias 'ScanBridge' -DisplayName 'ScanBridge' -FilePath $exe -ShowInWebAccess $true -ErrorAction Stop | Out-Null
          }
          Say ('Published as a RemoteApp in the collection ' + $c.CollectionName + '.')
        }
        if ($cols.Count -eq 0) { Say 'No Remote Desktop session collection found, so it was not published as a RemoteApp.' }
      } catch {
        Say 'Not published as a RemoteApp here: run the install on the Remote Desktop Connection Broker, or publish ScanBridge.exe from Server Manager.'
      }
    } else {
      Link 'ScanBridge client' '--client'
      New-ItemProperty -Path $run -Name 'ScanBridgeClient' -Value ('"' + $exe + '" --client --tray') -PropertyType String -Force | Out-Null
      Get-NetFirewallRule -DisplayName 'ScanBridge client' -ErrorAction SilentlyContinue | Remove-NetFirewallRule
      New-NetFirewallRule -DisplayName 'ScanBridge client' -Direction Inbound -Protocol TCP -LocalPort $Port -Program $exe -Action Allow -Profile Domain,Private | Out-Null
      # The plugin Remote Desktop apps load, so scans travel inside the Remote Desktop connection.
      if ($Plugin -and (Test-Path $Plugin)) {
        try { Copy-Item -Force -Path $Plugin -Destination $dll } catch {
          if (-not (Test-Path $dll)) { throw 'Close every Remote Desktop window and Windows App, then install again.' }
          Say 'Kept the Remote Desktop plugin already installed (it is in use).'
        }
      }
      if (Test-Path $dll) {
        New-Item -Force -Path $addin | Out-Null
        New-ItemProperty -Path $addin -Name 'Name' -Value $dll -PropertyType String -Force | Out-Null
        Say 'Remote Desktop plugin registered.'
      }
      Say 'Installed the client.'
    }
  } else {
    Get-Process -Name 'ScanBridge' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Stop-Process -Force
    try {
      Import-Module RemoteDesktop -ErrorAction Stop
      foreach ($c in @(Get-RDSessionCollection -ErrorAction Stop)) {
        Remove-RDRemoteApp -CollectionName $c.CollectionName -Alias 'ScanBridge' -Force -ErrorAction SilentlyContinue
      }
    } catch {}
    Remove-ItemProperty -Path $run -Name 'ScanBridgeClient' -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $addin
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $setup
    # Move back the scanner drivers the server install set aside.
    foreach ($kind in @('twain_32', 'twain_64')) {
      $from = Join-Path $aside $kind
      foreach ($f in @(Get-ChildItem -Path $from -ErrorAction SilentlyContinue)) {
        $to = Join-Path (Join-Path $env:WINDIR $kind) ($f.Name -replace '\.\d{14}$', '')
        if (-not (Test-Path $to)) { try { Move-Item -Path $f.FullName -Destination $to -ErrorAction Stop } catch {} }
      }
    }
    foreach ($d in $drivers) { Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $d[0] }
    Get-NetFirewallRule -DisplayName 'ScanBridge client' -ErrorAction SilentlyContinue | Remove-NetFirewallRule
    Unregister-ScheduledTask -TaskName 'ScanBridge hub' -Confirm:$false -ErrorAction SilentlyContinue
    Get-NetFirewallRule -DisplayName 'ScanBridge hub' -ErrorAction SilentlyContinue | Remove-NetFirewallRule
    Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $menu 'ScanBridge.lnk'), (Join-Path $menu 'ScanBridge client.lnk')
    # The running copy can't delete itself; leave the folder for the next start to clean.
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $dir
    Say 'Removed ScanBridge.'
  }
  exit 0
} catch { Say ('Failed: ' + $_.Exception.Message); exit 1 }
"#;

/// Where Remote Desktop apps look for plugins (this person's settings; the installer writes the
/// same key for every user).
const ADDIN_KEY: &str = r"HKCU\Software\Microsoft\Terminal Server Client\Default\AddIns\ScanBridge";

/// The Remote Desktop plugin, carried inside the Windows build.
#[cfg(rdp_plugin)]
const RDP_PLUGIN: Option<&[u8]> = Some(include_bytes!(env!("SCANBRIDGE_RDP_DLL")));
#[cfg(not(rdp_plugin))]
const RDP_PLUGIN: Option<&[u8]> = None;

/// The scanner driver (32-bit, 64-bit) that programs such as Microsoft Access scan through,
/// carried inside the Windows build.
#[cfg(twain_ds)]
const TWAIN_DS: Option<(&[u8], &[u8])> = Some((include_bytes!(env!("SCANBRIDGE_DS32")), include_bytes!(env!("SCANBRIDGE_DS64"))));
#[cfg(not(twain_ds))]
const TWAIN_DS: Option<(&[u8], &[u8])> = None;

/// Called each time the client starts (it starts at sign-in for every user of the computer):
/// registers the Remote Desktop plugin in this person's own settings too, because some Remote
/// Desktop apps (Windows App) only read those, and the installer could only write them for the
/// person who installed. Does nothing when it is already there or not installed.
#[cfg(windows)]
pub fn register_plugin_for_this_user() {
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(dir) = exe.parent() else { return };
    let dll = dir.join("scanbridge_rdp.dll");
    if !dll.exists() {
        return;
    }
    let want = dll.to_string_lossy().to_string();
    let known = hidden(Command::new("reg").args(["query", ADDIN_KEY, "/v", "Name"]))
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains(&want.to_lowercase()))
        .unwrap_or(false);
    if !known {
        let _ = hidden(Command::new("reg").args(["add", ADDIN_KEY, "/v", "Name", "/t", "REG_SZ", "/d", &want, "/f"])).status();
        crate::model::log_line(true, "Registered the Remote Desktop plugin for this user.");
    }
}

/// Makes the ScanBridge scanner driver the one programs pick by themselves for this person
/// (`--default-scanner`, run once per user at sign-in on the server, and whenever ScanBridge
/// starts there). Two places, for the two kinds of TWAIN manager programs use: the older one
/// reads the [TWAIN] section of win.ini, the newer one this person's registry.
#[cfg(windows)]
pub fn make_default_scanner() {
    let win = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    // Access is usually 32-bit, so the 32-bit driver comes first.
    let Some(ds) = ["twain_32", "twain_64"]
        .iter()
        .map(|k| PathBuf::from(&win).join(k).join("ScanBridge").join("ScanBridge.ds"))
        .find(|p| p.exists())
    else {
        return;
    };
    let path = ds.to_string_lossy().to_string();
    #[link(name = "kernel32")]
    extern "system" {
        fn WriteProfileStringW(app: *const u16, key: *const u16, value: *const u16) -> i32;
    }
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    // SAFETY: three NUL-terminated UTF-16 strings that live for the call.
    unsafe {
        WriteProfileStringW(wide("TWAIN").as_ptr(), wide("Default Source").as_ptr(), wide(&path).as_ptr());
    }
    let _ = hidden(Command::new("reg").args([
        "add",
        r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\TWAIN",
        "/v",
        "Default Source",
        "/t",
        "REG_SZ",
        "/d",
        &path,
        "/f",
    ]))
    .status();
    crate::model::log_line(true, &format!("ScanBridge is the scanner programs pick by themselves ({path})."));
}

/// Writes a bundled file next to the installer script for the elevated step to copy.
fn write_temp(dir: &std::path::Path, name: &str, bytes: Option<&[u8]>) -> Option<PathBuf> {
    let path = dir.join(format!("{}-{name}", std::process::id()));
    std::fs::write(&path, bytes?).ok()?;
    Some(path)
}

/// Runs a helper program without flashing a console window.
fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn current_exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| format!("Can't find this program's file ({e})."))
}

/// Installs this program in the given role. Returns a sentence for the person.
pub fn install(role: Role, port: u16) -> Result<String, String> {
    if cfg!(windows) {
        run_windows("install", role, port)
    } else {
        Err(WINDOWS_ONLY.into())
    }
}

/// ScanBridge is made for Windows (the Remote Desktop server and the users' Windows computers).
const WINDOWS_ONLY: &str = "ScanBridge installs on Windows only: the Remote Desktop server and the users' Windows computers.";

/// Removes what `install` added.
pub fn uninstall() -> Result<String, String> {
    if cfg!(windows) {
        run_windows("uninstall", Role::Server, crate::link::DEFAULT_PORT)
    } else {
        Err(WINDOWS_ONLY.into())
    }
}

/// Runs the installer script as administrator (Windows shows its usual permission prompt) and
/// waits for it.
fn run_windows(action: &str, role: Role, port: u16) -> Result<String, String> {
    let tmp = std::env::temp_dir();
    let script = tmp.join("scanbridge-install.ps1");
    let log = tmp.join(format!("scanbridge-install-{}.log", std::process::id()));
    std::fs::write(&script, WINDOWS_SCRIPT).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&log);
    let source = current_exe()?;
    let installing = action == "install";
    let plugin = if installing && role == Role::Client { write_temp(&tmp, "scanbridge_rdp.dll", RDP_PLUGIN) } else { None };
    let (ds32, ds64) = if installing && role == Role::Server {
        (write_temp(&tmp, "ScanBridge32.ds", TWAIN_DS.map(|d| d.0)), write_temp(&tmp, "ScanBridge64.ds", TWAIN_DS.map(|d| d.1)))
    } else {
        (None, None)
    };
    let mut extra = String::new();
    for (flag, file) in [("Plugin", &plugin), ("Ds32", &ds32), ("Ds64", &ds64)] {
        if let Some(p) = file {
            extra.push_str(&format!(" -{flag} \"{}\"", p.display()));
        }
    }
    let inner = format!(
        "-NoProfile -ExecutionPolicy Bypass -File \"{}\" -Action {} -Role {} -Source \"{}\" -Port {} -Log \"{}\"{}",
        script.display(),
        action,
        role.label(),
        source.display(),
        port,
        log.display(),
        extra
    );
    let outer = format!(
        "$p = Start-Process -FilePath powershell.exe -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ArgumentList '{}'; exit $p.ExitCode",
        inner.replace('\'', "''")
    );
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &outer]);
    let status = hidden(&mut cmd).status().map_err(|e| format!("Couldn't start the installer ({e})."))?;
    for p in [&plugin, &ds32, &ds64].into_iter().flatten() {
        let _ = std::fs::remove_file(p);
    }
    let said = std::fs::read_to_string(&log).unwrap_or_default().trim().to_string();
    let program_dir = PathBuf::from(std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into())).join("ScanBridge");
    if status.success() && !said.starts_with("Failed") {
        if action == "install" && role == Role::Client {
            // Also register the plugin for this person (some Remote Desktop apps only read their
            // own settings), then start the client as the person (not as administrator).
            let dll = program_dir.join("scanbridge_rdp.dll");
            if dll.exists() {
                let _ = hidden(Command::new("reg").args(["add", ADDIN_KEY, "/v", "Name", "/t", "REG_SZ", "/d"]).arg(&dll).arg("/f")).status();
            }
            let _ = Command::new(program_dir.join("ScanBridge.exe")).arg("--client").spawn();
        }
        #[cfg(windows)]
        if action == "install" && role == Role::Server {
            make_default_scanner();
        }
        if action == "uninstall" {
            let _ = hidden(Command::new("reg").args(["delete", ADDIN_KEY, "/f"])).status();
        }
        let rdp = said.contains("Remote Desktop plugin registered");
        Ok(match (action, role) {
            ("install", Role::Server) => {
                let remote_app = said.lines().filter(|l| l.contains("RemoteApp")).collect::<Vec<_>>().join(" ");
                let driver = if said.contains("Scanner driver installed") {
                    " Programs that scan, such as Microsoft Access, now list the scanner \"ScanBridge\": scanning there uses the scanner on the user's own computer."
                } else {
                    ""
                };
                let hub = if said.contains("Scan server hub started") {
                    " Clients that connect to the scan server by themselves now find it on port 47800 (leave their server name empty when they open this server with Remote Desktop)."
                } else {
                    " The scan server hub for clients that connect by themselves could not be set up; ScanBridge starts it while it is open."
                };
                let line = |prefix: &str| said.lines().find_map(|l| l.strip_prefix(prefix)).map(str::to_string);
                let mut others = String::new();
                if let Some(names) = line("Set aside scanner drivers: ") {
                    others.push_str(&format!(" Other scanner drivers on this server ({names}) only look for scanners plugged into the server, so they were set aside: programs now scan through ScanBridge. Removing ScanBridge puts them back."));
                }
                if let Some(names) = line("Scanner drivers in use: ") {
                    others.push_str(&format!(" The scanner drivers {names} are in use, so programs may still open them: close Access and other scanning programs for every user, then install again."));
                }
                format!("Installed the server. Every user finds ScanBridge in the Start menu.{driver}{others}{hub} {remote_app}").trim().to_string()
            }
            ("install", Role::Client) if rdp => format!(
                "Installed the client. It is running now and starts with Windows. Remote Desktop and Windows App now carry your scanners to the server: close and reopen your Remote Desktop connections or RemoteApps once. (On a network without Remote Desktop, the server reaches it on port {port}.)"
            ),
            ("install", Role::Client) => format!(
                "Installed the client. It is running now, starts with Windows, and the firewall lets the server reach it on port {port} (home and work networks)."
            ),
            _ => "ScanBridge was removed from this computer.".into(),
        })
    } else if said.is_empty() {
        Err("The installer didn't finish. It needs an administrator: answer Yes when Windows asks for permission.".into())
    } else {
        Err(said)
    }
}
