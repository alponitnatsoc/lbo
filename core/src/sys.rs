//! The only `unsafe` code of lbo: what the standard library does not offer. Every function here is safe to call.
//! What std already does safely is not here: a new process group (`CommandExt::process_group(0)`), advisory file
//! locks (`File::lock`, `lock_shared`, `try_lock`: flock, as the shell's perl used them).
#![allow(unsafe_code)]

use std::time::Duration;
use std::ffi::CString;
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

pub use libc::{SIGHUP, SIGINT, SIGKILL, SIGPIPE, SIGQUIT, SIGTERM};

fn checked(answer: libc::c_int) -> io::Result<()> {
    if answer == -1 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// `kill`: a negative number names a process group; signal 0 only asks.
pub fn kill(pid: i32, signal: i32) -> io::Result<()> {
    // SAFETY: kill takes two numbers and touches no memory of this program.
    checked(unsafe { libc::kill(pid, signal) })
}

/// Signals a whole process group.
pub fn kill_group(group: i32, signal: i32) -> io::Result<()> {
    if group <= 1 {
        return Err(io::Error::from(io::ErrorKind::InvalidInput)); // -0 and -1 would reach far too much
    }
    kill(-group, signal)
}

/// True only when the system says there is no such process; one that may not be signalled counts as there.
pub fn no_such_process(pid: i32) -> bool {
    kill(pid, 0).is_err_and(|e| e.raw_os_error() == Some(libc::ESRCH))
}

static CAUGHT: AtomicI32 = AtomicI32::new(0);
/// How many `Catch` live. One made inside another (a probe while the driver traps signals, or in threads) keeps what
/// was caught already: forgetting it would let a signal that came just before go unanswered.
static DEPTH: AtomicUsize = AtomicUsize::new(0);

extern "C" fn note(signal: libc::c_int) {
    CAUGHT.store(signal, Ordering::SeqCst); // an atomic store is safe inside a signal handler
}

fn action(handler: libc::sighandler_t) -> libc::sigaction {
    // SAFETY: sigaction is a C struct for which all zeroes is a valid value; the mask is then set up properly.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = handler;
        action.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut action.sa_mask);
        action
    }
}

fn install(signal: i32, new: &libc::sigaction) -> io::Result<libc::sigaction> {
    let mut old = action(libc::SIG_DFL);
    // SAFETY: both pointers are to live structs; the only handler ever installed is `note`, which is signal safe.
    checked(unsafe { libc::sigaction(signal, new, &mut old) })?;
    Ok(old)
}

/// While it lives, the signals given are only noted (see `caught`), like a shell's `trap`. Dropping it puts back what
/// was there before. A signal the caller of lbo ignores stays ignored, as in a shell.
pub struct Catch(Vec<(i32, libc::sigaction)>);

pub fn catch(signals: &[i32]) -> Catch {
    if DEPTH.fetch_add(1, Ordering::SeqCst) == 0 {
        CAUGHT.store(0, Ordering::SeqCst);
    }
    let handler = note as extern "C" fn(libc::c_int) as libc::sighandler_t;
    let mut before = Vec::new();
    for &signal in signals {
        if let Ok(old) = install(signal, &action(handler)) {
            if old.sa_sigaction == libc::SIG_IGN {
                let _ = install(signal, &old);
            } else {
                before.push((signal, old));
            }
        }
    }
    Catch(before)
}

/// The last signal that arrived since the outermost `catch`.
pub fn caught() -> Option<i32> {
    Some(CAUGHT.load(Ordering::SeqCst)).filter(|signal| *signal != 0)
}

impl Drop for Catch {
    fn drop(&mut self) {
        for (signal, old) in &self.0 {
            let _ = install(*signal, old);
        }
        DEPTH.fetch_sub(1, Ordering::SeqCst);
    }
}

/// `trap '' SIGNAL`: this process and what it starts from now on ignore it.
pub fn ignore(signal: i32) {
    let _ = install(signal, &action(libc::SIG_IGN));
}

/// The child starts with these signals at their defaults, as in a new terminal, also when lbo ignores them.
pub fn default_signals(command: &mut Command, signals: &'static [i32]) {
    let reset = move || {
        for &signal in signals {
            install(signal, &action(libc::SIG_DFL))?;
        }
        Ok(())
    };
    // SAFETY: between fork and exec only sigaction and sigemptyset run, both async-signal-safe; nothing allocates.
    unsafe { command.pre_exec(reset) };
}

fn set_descriptor_flags(fd: RawFd, flags: libc::c_int) -> io::Result<()> {
    // SAFETY: F_SETFD takes a number; a bad descriptor is an error, not undefined behaviour.
    checked(unsafe { libc::fcntl(fd, libc::F_SETFD, flags) })
}

/// The child inherits this open file, under the same descriptor number, and with it a flock held on it. The file must
/// stay open until the child has been started. Other files std opens are closed in children.
pub fn keep_open(command: &mut Command, file: &File) {
    let fd = file.as_raw_fd();
    // SAFETY: between fork and exec only fcntl runs, which is async-signal-safe.
    unsafe { command.pre_exec(move || set_descriptor_flags(fd, 0)) };
}

/// For a process that inherited a descriptor to keep: what it starts must not get it.
pub fn close_on_exec(fd: RawFd) -> io::Result<()> {
    set_descriptor_flags(fd, libc::FD_CLOEXEC)
}

/// Rows and columns of the terminal that standard output is; None when it is none (`stty size`).
pub fn terminal_size() -> Option<(u16, u16)> {
    let mut size = libc::winsize { ws_row: 0, ws_col: 0, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: TIOCGWINSZ writes one winsize to the pointer given.
    checked(unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut size) }).ok()?;
    Some((size.ws_row, size.ws_col))
}

/// The order in which the shell lists the names of a `*`: the locale's collation.
pub fn collate(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> std::cmp::Ordering {
    static LOCALE: std::sync::Once = std::sync::Once::new();
    // SAFETY: only the collation changes, once; nothing else here reads or writes the locale.
    LOCALE.call_once(|| unsafe {
        libc::setlocale(libc::LC_COLLATE, c"".as_ptr());
    });
    let (Ok(first), Ok(second)) = (CString::new(a.as_encoded_bytes()), CString::new(b.as_encoded_bytes())) else { return a.cmp(b) };
    // SAFETY: both are live, terminated strings that strcoll only reads.
    let order = unsafe { libc::strcoll(first.as_ptr(), second.as_ptr()) };
    order.cmp(&0).then_with(|| a.cmp(b))
}

/// A shell pattern as `case` reads it: `*` and `?` match `/` and a leading dot too; `\` takes the next character as it is.
pub fn pattern_matches(pattern: &[u8], name: &[u8]) -> bool {
    let (Ok(pattern), Ok(name)) = (CString::new(pattern), CString::new(name)) else { return false };
    // SAFETY: both are live, terminated strings that fnmatch only reads.
    unsafe { libc::fnmatch(pattern.as_ptr(), name.as_ptr(), 0) == 0 }
}

/// `read -rsn1 -t`: one key from standard input, without the Enter key or an echo. None when none came in time, a
/// signal arrived or there is no more input.
pub fn read_key(limit: Duration) -> Option<u8> {
    // SAFETY: termios is a C struct that may be all zeroes; tcgetattr fills it.
    let mut before: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: the pointer is to a live struct.
    let is_terminal = checked(unsafe { libc::tcgetattr(libc::STDIN_FILENO, &mut before) }).is_ok();
    let set = |terminal: &libc::termios| {
        // SAFETY: the pointer is to a live struct.
        let _ = checked(unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, terminal) });
    };
    if is_terminal {
        let mut single = before;
        single.c_lflag &= !(libc::ICANON | libc::ECHO);
        for (at, value) in [(libc::VMIN, 1), (libc::VTIME, 0)] {
            if let Some(slot) = single.c_cc.get_mut(at) {
                *slot = value;
            }
        }
        set(&single);
    }
    let mut ready = libc::pollfd { fd: libc::STDIN_FILENO, events: libc::POLLIN, revents: 0 };
    let millis = libc::c_int::try_from(limit.as_millis()).unwrap_or(libc::c_int::MAX);
    let mut key = 0u8;
    // SAFETY: one pollfd is passed, and read writes at most one byte into `key`.
    let read = unsafe { libc::poll(&mut ready, 1, millis) > 0 && libc::read(libc::STDIN_FILENO, (&raw mut key).cast(), 1) == 1 };
    if is_terminal {
        set(&before);
    }
    read.then_some(key)
}

/// Is there something to read from standard input within this time?
pub fn input_within(limit: Duration) -> bool {
    let mut ready = libc::pollfd { fd: libc::STDIN_FILENO, events: libc::POLLIN, revents: 0 };
    let millis = libc::c_int::try_from(limit.as_millis()).unwrap_or(libc::c_int::MAX);
    // SAFETY: one live pollfd is passed.
    unsafe { libc::poll(&mut ready, 1, millis) > 0 }
}

/// A moment as a clock and calendar show it.
pub struct Calendar {
    pub year: i32,
    /// 1 to 12
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// Seconds east of UTC.
    pub offset: i64,
}

unsafe extern "C" {
    fn tzset();
}

/// `localtime`, in the zone named or the local one. Naming a zone changes TZ for a moment: call it only while this
/// process has one thread.
pub fn calendar(seconds: i64, zone: Option<&str>) -> Option<Calendar> {
    let before = std::env::var_os("TZ");
    let set = |value: Option<&[u8]>| {
        // SAFETY: the callers' rule above: no other thread reads or writes the environment meanwhile.
        unsafe {
            match value.and_then(|value| CString::new(value).ok()) {
                Some(value) => libc::setenv(c"TZ".as_ptr(), value.as_ptr(), 1),
                None => libc::unsetenv(c"TZ".as_ptr()),
            };
            tzset();
        }
    };
    if let Some(zone) = zone {
        set(Some(zone.as_bytes()));
    }
    let moment = seconds as libc::time_t;
    // SAFETY: tm is a C struct that may be all zeroes; localtime_r writes only into it.
    let (tm, ok) = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let ok = !libc::localtime_r(&moment, &mut tm).is_null();
        (tm, ok)
    };
    if zone.is_some() {
        set(before.as_ref().map(|value| value.as_encoded_bytes()));
    }
    ok.then(|| Calendar {
        year: tm.tm_year + 1900,
        month: tm.tm_mon as u32 + 1,
        day: tm.tm_mday as u32,
        hour: tm.tm_hour as u32,
        minute: tm.tm_min as u32,
        second: tm.tm_sec as u32,
        offset: tm.tm_gmtoff,
    })
}
