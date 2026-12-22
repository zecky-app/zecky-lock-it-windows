//! Starting and stopping the node programs.
//!
//! # The clean stop, and why Windows needs a helper
//!
//! Zakura and Zaino finish their database writes and exit cleanly when they
//! receive Ctrl-C; a hard kill can leave the database needing repair. On
//! macOS and Linux, Lock it sends `SIGINT`. Windows has no such signal, and
//! Zakura's RPC `stop` works on Regtest only, so the only clean way in is the
//! console's Ctrl-C event. A windowed app cannot send that directly:
//!
//! 1. Each node program is started with its own hidden console
//!    (`CREATE_NO_WINDOW`).
//! 2. To stop one, Lock it starts **a copy of itself** with
//!    [`STOP_HELPER_FLAG`] and the program's process id. That short-lived
//!    helper attaches to the node's console, ignores Ctrl-C itself, sends
//!    Ctrl-C to everything on that console, and exits.
//! 3. Lock it waits for the node to exit, and only kills it after
//!    [`STOP_GRACE`] has passed.
//!
//! Attaching to another console changes process-wide state, which is why it
//! happens in a separate process and never inside the app itself.
//!
//! The app's `main` must call [`run_stop_helper_if_asked`] first thing.
//!
//! # Children never outlive the app
//!
//! On Windows every node program is put in a job object that kills it when
//! the app's last handle to the job closes, so a crash of Lock it cannot leave
//! a node running in the background.

use std::{
    fs::{File, OpenOptions},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

use crate::{Error, Result};

/// The argument that turns the app into the stop helper.
pub const STOP_HELPER_FLAG: &str = "--lockit-send-ctrl-c";

/// How long a node program gets to finish after Ctrl-C before it is killed.
pub const STOP_GRACE: Duration = Duration::from_secs(90);

/// If this process was started as the stop helper, does the helper's work and
/// returns the exit code to end with. Otherwise returns `None` at once.
///
/// Call this first thing in `main`:
///
/// ```ignore
/// if let Some(code) = lockit_node::process::run_stop_helper_if_asked() {
///     std::process::exit(code);
/// }
/// ```
pub fn run_stop_helper_if_asked() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(STOP_HELPER_FLAG) {
        return None;
    }
    let Some(pid) = args.next().and_then(|text| text.parse::<u32>().ok()) else {
        return Some(2);
    };
    Some(match platform::send_ctrl_c(pid) {
        Ok(()) => 0,
        Err(_) => 1,
    })
}

/// Keeps the node programs tied to the app's lifetime.
pub struct ProcessGroup {
    inner: platform::Group,
}

impl ProcessGroup {
    /// Creates the group.
    pub fn new() -> Result<Self> {
        Ok(Self { inner: platform::Group::new()? })
    }
}

/// One running node program.
pub struct NodeProcess {
    name: String,
    child: Child,
    log: PathBuf,
}

impl NodeProcess {
    /// Starts `program` with `args`, its output going to `log`.
    ///
    /// The previous log is kept as `<name>.old.log`.
    pub fn start(
        group: &ProcessGroup,
        name: &str,
        program: &Path,
        args: &[&std::ffi::OsStr],
        log: &Path,
    ) -> Result<Self> {
        Self::start_with_env(group, name, program, args, log, &[])
    }

    /// As [`NodeProcess::start`], with these environment variables set.
    pub fn start_with_env(
        group: &ProcessGroup,
        name: &str,
        program: &Path,
        args: &[&std::ffi::OsStr],
        log: &Path,
        env: &[(&str, &str)],
    ) -> Result<Self> {
        if !program.is_file() {
            return Err(Error::MissingProgram(program.display().to_string()));
        }
        if log.exists() {
            let old = log.with_extension("old.log");
            let _ = std::fs::rename(log, old);
        }
        let out = open_log(log)?;
        let err = out.try_clone().map_err(|e| Error::io("opening the node log", e))?;

        let mut command = Command::new(program);
        command.args(args).stdin(Stdio::null()).stdout(out).stderr(err);
        // Zakura (and Zebra before it) reads any ZAKURA_ or ZEBRA_ variable as
        // a setting, and stops at an unknown one. Go Max's settings come from
        // its own config file only.
        for key in stray_settings(std::env::vars_os().map(|(key, _)| key)) {
            command.env_remove(key);
        }
        for (key, value) in env {
            command.env(key, value);
        }
        platform::prepare(&mut command);
        let child = command.spawn().map_err(|source| Error::Spawn { program: name.to_owned(), source })?;
        group.inner.adopt(&child)?;
        Ok(Self { name: name.to_owned(), child, log: log.to_owned() })
    }

    /// The program's name, for messages.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The program's process id.
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// Where its output goes.
    pub fn log(&self) -> &Path {
        &self.log
    }

    /// `Ok(())` while running; an error saying how it ended otherwise.
    pub fn check_running(&mut self) -> Result<()> {
        match self.child.try_wait() {
            Ok(None) => Ok(()),
            Ok(Some(status)) => Err(self.exited(status)),
            Err(e) => Err(Error::io(format!("checking on {}", self.name), e)),
        }
    }

    /// Asks the program to stop cleanly, waits up to `grace`, then kills it.
    ///
    /// Returns `true` only if it was running when asked and then stopped by
    /// itself. A program that had already ended (for example after a crash)
    /// does not count as a clean stop.
    pub fn stop(mut self, grace: Duration) -> Result<bool> {
        if let Ok(Some(_)) = self.child.try_wait() {
            return Ok(false);
        }
        // A failed request is not fatal: the kill below still ends it.
        let _ = platform::request_stop(&self.child);

        let deadline = Instant::now() + grace;
        while Instant::now() < deadline {
            match self.child.try_wait() {
                Ok(Some(_)) => return Ok(true),
                Ok(None) => std::thread::sleep(Duration::from_millis(200)),
                Err(e) => return Err(Error::io(format!("waiting for {}", self.name), e)),
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        Ok(false)
    }

    fn exited(&self, status: ExitStatus) -> Error {
        Error::Exited { program: self.name.clone(), code: status.code(), log: self.log.display().to_string() }
    }
}

fn open_log(path: &Path) -> Result<File> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| Error::io(format!("opening {}", path.display()), e))
}

#[cfg(unix)]
mod platform {
    use std::process::{Child, Command};

    use crate::Result;

    pub struct Group;

    impl Group {
        pub fn new() -> Result<Self> {
            Ok(Self)
        }

        pub fn adopt(&self, _child: &Child) -> Result<()> {
            Ok(())
        }
    }

    pub fn prepare(command: &mut Command) {
        use std::os::unix::process::CommandExt;
        // Its own process group, so a Ctrl-C typed in a terminal running the
        // app reaches the app only; the app then stops the node in order.
        command.process_group(0);
    }

    pub fn request_stop(child: &Child) -> std::io::Result<()> {
        let pid = child.id() as libc::pid_t;
        // SAFETY: sends a signal to our own child; no memory is involved.
        if unsafe { libc::kill(pid, libc::SIGINT) } == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }

    pub fn send_ctrl_c(_pid: u32) -> std::io::Result<()> {
        Err(std::io::Error::other("the stop helper is only needed on Windows"))
    }
}

#[cfg(windows)]
mod platform {
    use std::{
        os::windows::{io::AsRawHandle, process::CommandExt},
        process::{Child, Command, Stdio},
        time::Duration,
    };

    use windows::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::{
            Console::{AttachConsole, FreeConsole, GenerateConsoleCtrlEvent, SetConsoleCtrlHandler, CTRL_C_EVENT},
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
                SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            },
            Threading::{CREATE_NO_WINDOW, DETACHED_PROCESS},
        },
    };

    use super::STOP_HELPER_FLAG;
    use crate::{Error, Result};

    pub struct Group {
        job: HANDLE,
    }

    // The job handle is only used through thread-safe system calls.
    unsafe impl Send for Group {}
    unsafe impl Sync for Group {}

    impl Group {
        pub fn new() -> Result<Self> {
            // SAFETY: creates an unnamed job object owned by this process.
            let job = unsafe { CreateJobObjectW(None, None) }.map_err(platform)?;
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: `limits` is the structure this information class expects.
            unsafe {
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            }
            .map_err(platform)?;
            Ok(Self { job })
        }

        pub fn adopt(&self, child: &Child) -> Result<()> {
            let process = HANDLE(child.as_raw_handle());
            // SAFETY: both handles are valid for the duration of the call.
            unsafe { AssignProcessToJobObject(self.job, process) }.map_err(platform)
        }
    }

    impl Drop for Group {
        fn drop(&mut self) {
            // Closing the last handle kills whatever is still in the job.
            // SAFETY: the handle is ours and closed once.
            unsafe {
                let _ = CloseHandle(self.job);
            }
        }
    }

    pub fn prepare(command: &mut Command) {
        // A program started with Ctrl-C ignored passes that on to everything
        // it starts, and the node would then never hear the clean stop
        // (GitHub's Windows runners start programs that way). Take it back
        // first, so the node programs listen for Ctrl-C.
        // SAFETY: a plain flag on this process; no handler is installed.
        unsafe {
            let _ = SetConsoleCtrlHandler(None, false);
        }
        // A console of its own, without a window: needed for the clean stop.
        command.creation_flags(CREATE_NO_WINDOW.0);
    }

    /// Starts the stop helper (a copy of this program) and waits for it.
    pub fn request_stop(child: &Child) -> std::io::Result<()> {
        let me = std::env::current_exe()?;
        let mut helper = Command::new(me)
            .arg(STOP_HELPER_FLAG)
            .arg(child.id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS.0)
            .spawn()?;
        for _ in 0..50 {
            if helper.try_wait()?.is_some() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = helper.kill();
        Err(std::io::Error::other("the stop helper did not finish"))
    }

    /// The helper's work. Runs in its own short-lived process.
    pub fn send_ctrl_c(pid: u32) -> std::io::Result<()> {
        // SAFETY: plain console calls on this process's own console state.
        unsafe {
            let _ = FreeConsole();
            AttachConsole(pid).map_err(io)?;
            // Ignore Ctrl-C ourselves; it goes to everyone on the console.
            SetConsoleCtrlHandler(None, true).map_err(io)?;
            let sent = GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0).map_err(io);
            let _ = FreeConsole();
            sent
        }
    }

    fn platform(error: windows::core::Error) -> Error {
        Error::Platform(error.message())
    }

    fn io(error: windows::core::Error) -> std::io::Error {
        std::io::Error::other(error.message())
    }
}

/// Environment variables the node programs would read as settings.
fn stray_settings(keys: impl Iterator<Item = std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    keys.filter(|key| {
        let key = key.to_string_lossy().to_ascii_uppercase();
        // RUST_LOG too: how much the node logs is Lock it's choice, never a
        // variable left in the environment (Lock it Mac, 22 Nov 2026).
        key == "RUST_LOG" || ["ZAKURA_", "ZEBRA_", "ZAINO_"].iter().any(|prefix| key.starts_with(prefix))
    })
    .collect()
}

#[cfg(test)]
mod stray_tests {
    #[test]
    fn node_settings_from_the_environment_are_left_out() {
        let keys = ["ZAKURA_REF", "zebra_network__listen_addr", "ZAINO_X", "PATH", "ZAKURAX"].map(std::ffi::OsString::from);
        let stray = super::stray_settings(keys.into_iter());
        assert_eq!(stray, ["ZAKURA_REF", "zebra_network__listen_addr", "ZAINO_X"].map(std::ffi::OsString::from));
    }
}

/// The launch argument for detailed Go Max logs: for this launch only, never
/// a saved setting, so the detailed logs (with addresses) cannot stay on
/// (Lock it Mac, 22 Nov 2026). Start Lock it once with it to find a fault:
/// `"Zecky Lock it.exe" --go-max-detailed-logs`.
pub const DETAILED_LOGS_ARG: &str = "--go-max-detailed-logs";

/// Whether this launch asked for detailed logs.
pub fn detailed_logs(args: impl IntoIterator<Item = String>) -> bool {
    args.into_iter().any(|a| a == DETAILED_LOGS_ARG)
}

/// Zaino's environment: warnings only, unless this launch asked for detail;
/// no colour codes in its log file.
pub fn zaino_env(detailed: bool) -> [(&'static str, &'static str); 2] {
    [("RUST_LOG", if detailed { "info" } else { "warn" }), ("ZAINOLOG_COLOR", "false")]
}

#[cfg(test)]
mod log_tests {
    use super::*;

    #[test]
    fn detailed_logs_only_from_this_launch() {
        assert!(!detailed_logs(["lockit.exe".to_string()]));
        assert!(detailed_logs(["lockit.exe".to_string(), DETAILED_LOGS_ARG.to_string()]));
        assert!(!detailed_logs(["lockit.exe".to_string(), "--go-max-detailed-logs=no".to_string()]));
        assert_eq!(zaino_env(false)[0], ("RUST_LOG", "warn"));
        assert_eq!(zaino_env(true)[0], ("RUST_LOG", "info"));
    }

    #[test]
    fn rust_log_from_the_environment_never_reaches_the_node() {
        let keys = ["PATH", "RUST_LOG", "rust_log", "ZAINO_X"].map(std::ffi::OsString::from);
        assert_eq!(stray_settings(keys.into_iter()), ["RUST_LOG", "rust_log", "ZAINO_X"].map(std::ffi::OsString::from));
    }
}

/// The process listening on 127.0.0.1:`port` (or on all addresses), if
/// any. Lock it only reads from Go Max's wallet port when its own Zaino
/// holds it, so another program that took the port first is never trusted
/// (audit LW-14).
#[cfg(windows)]
pub fn listener_pid(port: u16) -> Option<u32> {
    use windows::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER};
    const AF_INET: u32 = 2;
    let mut size = 0u32;
    // SAFETY: a size query with no buffer.
    unsafe { GetExtendedTcpTable(None, &mut size, false, AF_INET, TCP_TABLE_OWNER_PID_LISTENER, 0) };
    if size == 0 {
        return None;
    }
    // u32s keep the table aligned for its rows.
    let mut buf = vec![0u32; (size as usize).div_ceil(4) + 1];
    size = (buf.len() * 4) as u32;
    // SAFETY: `buf` holds `size` bytes.
    let status = unsafe { GetExtendedTcpTable(Some(buf.as_mut_ptr().cast()), &mut size, false, AF_INET, TCP_TABLE_OWNER_PID_LISTENER, 0) };
    if status != 0 {
        return None;
    }
    let count = buf[0] as usize;
    let rows_bytes = (buf.len() - 1) * 4;
    if count * std::mem::size_of::<MIB_TCPROW_OWNER_PID>() > rows_bytes {
        return None;
    }
    // SAFETY: the table is `count` rows after the u32 count, checked above.
    let rows = unsafe { std::slice::from_raw_parts(buf.as_ptr().add(1).cast::<MIB_TCPROW_OWNER_PID>(), count) };
    rows.iter().find_map(|row| {
        let row_port = u16::from_be((row.dwLocalPort & 0xffff) as u16);
        let addr = u32::from_be(row.dwLocalAddr);
        (row_port == port && (addr == 0x7f00_0001 || addr == 0)).then_some(row.dwOwningPid)
    })
}

/// Elsewhere (the Mac and Linux builds of this crate are for tests only):
/// unknown, so nothing is refused.
#[cfg(not(windows))]
pub fn listener_pid(_port: u16) -> Option<u32> {
    None
}

/// One IPv4 address of a network adapter on this PC.
#[derive(Clone, Debug)]
pub struct AdapterAddress {
    /// The adapter's name ("Tailscale", "Wi-Fi").
    pub name: String,
    /// Its description ("Tailscale Tunnel").
    pub description: String,
    /// The adapter is up.
    pub up: bool,
    /// The address.
    pub ipv4: [u8; 4],
}

/// Whether Tailscale runs on this PC: its adapter is up and holds an address
/// in 100.64.0.0/10 (audit NEW-03, as Lock it Mac b85f766). The same range
/// on another adapter is a carrier's NAT, not Tailscale.
pub fn has_tailnet_address(addresses: &[AdapterAddress]) -> bool {
    addresses.iter().any(|a| {
        let tailscale = a.name.to_ascii_lowercase().contains("tailscale") || a.description.to_ascii_lowercase().contains("tailscale");
        a.up && tailscale && a.ipv4[0] == 100 && (64..=127).contains(&a.ipv4[1])
    })
}

/// Whether Tailscale runs on this PC now (read from Windows each time).
pub fn tailscale_up() -> bool {
    has_tailnet_address(&adapter_addresses())
}

/// Every IPv4 address of this PC's network adapters.
#[cfg(windows)]
pub fn adapter_addresses() -> Vec<AdapterAddress> {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    const ERROR_BUFFER_OVERFLOW: u32 = 111;
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 16 * 1024u32;
    for _ in 0..3 {
        // u64s keep the list aligned for its structs.
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: `buf` holds at least `size` bytes.
        let status = unsafe { GetAdaptersAddresses(AF_INET.0 as u32, flags, None, Some(buf.as_mut_ptr().cast()), &mut size) };
        if status == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        if status != 0 {
            return Vec::new();
        }
        let mut list = Vec::new();
        let mut item = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while !item.is_null() {
            // SAFETY: a linked list Windows wrote into `buf`, which lives on.
            let adapter = unsafe { &*item };
            let name = unsafe { adapter.FriendlyName.to_string() }.unwrap_or_default();
            let description = unsafe { adapter.Description.to_string() }.unwrap_or_default();
            let up = adapter.OperStatus == IfOperStatusUp;
            let mut unicast = adapter.FirstUnicastAddress;
            while !unicast.is_null() {
                // SAFETY: as above.
                let address = unsafe { &*unicast };
                let socket = address.Address.lpSockaddr;
                if !socket.is_null() && unsafe { (*socket).sa_family } == AF_INET {
                    // SAFETY: an AF_INET address is a SOCKADDR_IN.
                    let ip = unsafe { (*socket.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr }.to_ne_bytes();
                    list.push(AdapterAddress { name: name.clone(), description: description.clone(), up, ipv4: ip });
                }
                unicast = address.Next;
            }
            item = adapter.Next;
        }
        return list;
    }
    Vec::new()
}

/// Elsewhere (tests only): no adapters, so Tailscale is not up.
#[cfg(not(windows))]
pub fn adapter_addresses() -> Vec<AdapterAddress> {
    Vec::new()
}

#[cfg(test)]
mod tailscale_tests {
    use super::{has_tailnet_address, AdapterAddress};

    fn at(name: &str, up: bool, ipv4: [u8; 4]) -> AdapterAddress {
        AdapterAddress { name: name.into(), description: String::new(), up, ipv4 }
    }

    #[test]
    fn a_tailscale_address_needs_tailscale_up_on_this_pc() {
        assert!(has_tailnet_address(&[at("Wi-Fi", true, [192, 168, 1, 5]), at("Tailscale", true, [100, 101, 102, 103])]));
        assert!(!has_tailnet_address(&[at("Wi-Fi", true, [100, 70, 1, 2])]), "a carrier's NAT on Wi-Fi is not Tailscale");
        assert!(!has_tailnet_address(&[at("Tailscale", false, [100, 101, 102, 103])]), "Tailscale's adapter is down");
        assert!(!has_tailnet_address(&[at("Tailscale", true, [100, 128, 0, 1])]), "outside 100.64/10");
        assert!(!has_tailnet_address(&[at("WireGuard", true, [10, 8, 0, 2])]), "another VPN");
        assert!(!has_tailnet_address(&[]));
        let by_description = AdapterAddress { name: "Ethernet 3".into(), description: "Tailscale Tunnel".into(), up: true, ipv4: [100, 64, 0, 9] };
        assert!(has_tailnet_address(&[by_description]));
    }
}
