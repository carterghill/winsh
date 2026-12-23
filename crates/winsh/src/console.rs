//! Terminal input and the CLI's Windows Ctrl+C handler. The library never
//! installs process-wide handlers.
use std::{
    fs::File,
    io::{self, Read},
};

/// Read redirected source without read-ahead. A child inheriting stdin must be
/// able to consume bytes following its command line.
pub fn redirected_stdin() -> io::Result<File> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsHandle;
        Ok(io::stdin().as_handle().try_clone_to_owned()?.into())
    }
    #[cfg(unix)]
    {
        use std::os::fd::AsFd;
        Ok(io::stdin().as_fd().try_clone_to_owned()?.into())
    }
}

pub fn read_line_unbuffered(input: &mut File, line: &mut String) -> io::Result<usize> {
    let mut bytes = Vec::new();
    let mut byte = [0];
    loop {
        match input.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                bytes.push(byte[0]);
                if byte[0] == b'\n' {
                    break;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted && !bytes.is_empty() => {
                continue;
            }
            Err(error) => return Err(error),
        }
    }
    let count = bytes.len();
    *line = String::from_utf8(bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(count)
}

#[cfg(windows)]
pub use windows::{
    Handler, advertise_prompt, advertise_selection, notify_copy, read_line, report_directory,
    resume_terminal,
};

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use std::{
        io::{self, Write},
        os::windows::{
            ffi::OsStrExt,
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
        },
        path::Path,
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_OPERATION_ABORTED, GetLastError, SetLastError},
        System::Console::{
            CONSOLE_READCONSOLE_CONTROL, CTRL_BREAK_EVENT, CTRL_C_EVENT,
            ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleCP, GetStdHandle, ReadConsoleW,
            STD_INPUT_HANDLE, SetConsoleCtrlHandler, SetConsoleTitleW,
        },
    };

    // The bootstrap pipes carry session state and a startup acknowledgement.
    // Switch back to the same console before the line editor opens its handles.
    pub fn resume_terminal() -> io::Result<std::fs::File> {
        use std::{
            fs::File,
            os::windows::io::{AsHandle, IntoRawHandle},
        };
        use windows_sys::Win32::System::Console::{STD_OUTPUT_HANDLE, SetStdHandle};
        let reply = File::from(io::stdout().as_handle().try_clone_to_owned()?);
        for (kind, name) in [(STD_INPUT_HANDLE, "CONIN$"), (STD_OUTPUT_HANDLE, "CONOUT$")] {
            let file = File::options().read(true).write(true).open(name)?;
            // SAFETY: on success the handle remains open for the process lifetime.
            if unsafe { SetStdHandle(kind, file.as_raw_handle()) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let _ = file.into_raw_handle();
        }
        Ok(reply)
    }

    fn terminal_event(suffix: &str) -> Option<OwnedHandle> {
        let mut name = std::env::var_os("WINSH_TERMINAL_STOP_EVENT")?;
        name.push(suffix);
        let wide: Vec<_> = name.encode_wide().chain([0]).collect();
        // SAFETY: the name is NUL terminated. The caller owns the resulting handle.
        let raw = unsafe {
            windows_sys::Win32::System::Threading::CreateEventW(
                std::ptr::null(),
                0,
                0,
                wide.as_ptr(),
            )
        };
        (!raw.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(raw) })
    }

    pub fn advertise_prompt() -> Option<OwnedHandle> {
        terminal_event("-prompt")
    }

    pub fn advertise_selection() -> Option<OwnedHandle> {
        terminal_event("-selection")
    }

    pub fn notify_copy() {
        if let Some(event) = terminal_event("-copied") {
            // SAFETY: the named event stays open for the duration of SetEvent.
            unsafe { windows_sys::Win32::System::Threading::SetEvent(event.as_raw_handle()) };
        }
    }

    pub fn report_directory(cwd: &Path) {
        let name = cwd.file_name().unwrap_or(cwd.as_os_str());
        let title: Vec<_> = name.encode_wide().chain([0]).collect();
        // SAFETY: title is NUL terminated and lives through the call.
        unsafe { SetConsoleTitleW(title.as_ptr()) };

        // Report the absolute directory separately from the editable tab title.
        // Querying console mode also keeps the sequence out of redirected stderr.
        if std::env::var_os("WINSH_TERMINAL_STOP_EVENT").is_some()
            && let Some(path) = cwd.to_str()
            && !path.chars().any(char::is_control)
        {
            let mut output = io::stderr();
            let vt = ENABLE_VIRTUAL_TERMINAL_PROCESSING;
            if winapi_util::console::mode(&output).is_ok_and(|flags| {
                flags & vt != 0 || winapi_util::console::set_mode(&output, flags | vt).is_ok()
            }) {
                // A crashed VT app may have left Kitty keyboard modes pushed.
                // Return to native input before the shell reads the next line.
                let _ = write!(output, "\x1b[<65535u\x1b]9;9;\"{path}\"\x1b\\");
            }
        }
    }

    // Protect the shell process. ReadConsoleW reports interrupted input itself,
    // and native child exit status reports interruption during execution.
    unsafe extern "system" fn handler(event: u32) -> i32 {
        match event {
            CTRL_C_EVENT => winsh::interrupt_foreground(),
            CTRL_BREAK_EVENT => winsh::stop_foreground(),
            _ => return 0,
        }
        1
    }

    pub struct Handler(bool);

    impl Handler {
        pub fn install() -> io::Result<Self> {
            // SAFETY: GetConsoleCP queries this process's console association.
            if unsafe { GetConsoleCP() } == 0 {
                return Ok(Self(false));
            }
            // SAFETY: clear an inherited ignore-Ctrl+C attribute. Registering a
            // callback alone does not clear it, and children would inherit it.
            if unsafe { SetConsoleCtrlHandler(None, 0) } == 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: the callback has the Windows ABI, static lifetime, and
            // no state. A non-null handler doesn't make children
            // inherit the special "ignore Ctrl+C" setting.
            if unsafe { SetConsoleCtrlHandler(Some(handler), 1) } == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(Self(true))
            }
        }
    }

    impl Drop for Handler {
        fn drop(&mut self) {
            if !self.0 {
                return;
            }
            // SAFETY: unregister the same static function installed above.
            unsafe { SetConsoleCtrlHandler(Some(handler), 0) };
        }
    }

    /// Unlike std's Windows Stdin reader, return Ctrl+C to the input loop instead
    /// of silently retrying ReadConsoleW. Accumulate UTF-16 before converting so
    /// even a surrogate pair split across reads is preserved.
    pub fn read_line(line: &mut String) -> io::Result<usize> {
        let control = CONSOLE_READCONSOLE_CONTROL {
            nLength: size_of::<CONSOLE_READCONSOLE_CONTROL>() as u32,
            nInitialChars: 0,
            dwCtrlWakeupMask: 1 << 0x1a, // Ctrl+Z: Windows console EOF.
            dwControlKeyState: 0,
        };
        let mut units = Vec::new();
        loop {
            let mut buffer = [0u16; 256];
            let mut count = 0;
            // SAFETY: valid initialized UTF-16 buffer, bounded length, and valid
            // output/control pointers. The standard input handle is borrowed.
            let (success, error) = unsafe {
                SetLastError(0);
                let success = ReadConsoleW(
                    GetStdHandle(STD_INPUT_HANDLE),
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    &mut count,
                    &control,
                );
                (success, GetLastError())
            };
            if error == ERROR_OPERATION_ABORTED && (success == 0 || count == 0) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if success == 0 {
                return Err(io::Error::from_raw_os_error(error as i32));
            }
            units.extend_from_slice(&buffer[..count as usize]);
            if units.last() == Some(&0x1a) {
                units.pop();
                break;
            }
            if count == 0 || units.last() == Some(&u16::from(b'\n')) {
                break;
            }
        }
        *line = String::from_utf16(&units)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        Ok(line.len())
    }
}

#[cfg(unix)]
pub use unix::Handler;
#[cfg(unix)]
#[allow(unsafe_code)]
mod unix {
    use std::io;
    pub struct Handler(Vec<(i32, libc::sigaction)>);
    extern "C" fn signal(number: i32) {
        if number == libc::SIGINT {
            winsh::interrupt_foreground();
        } else {
            winsh::notify_signal(number);
        }
    }
    impl Handler {
        pub fn install() -> io::Result<Self> {
            let mut handler = Self(Vec::new());
            for number in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM] {
                // SAFETY: sigaction fills old; action is initialized with a valid
                // C signal handler and an empty mask. The handler only updates atomics.
                unsafe {
                    let mut old = std::mem::zeroed::<libc::sigaction>();
                    if libc::sigaction(number, std::ptr::null(), &mut old) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    if old.sa_sigaction == libc::SIG_IGN {
                        continue;
                    }
                    let mut action = std::mem::zeroed::<libc::sigaction>();
                    action.sa_sigaction = signal as *const () as usize;
                    libc::sigemptyset(&mut action.sa_mask);
                    if libc::sigaction(number, &action, std::ptr::null_mut()) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    handler.0.push((number, old));
                }
            }
            Ok(handler)
        }
    }
    impl Drop for Handler {
        fn drop(&mut self) {
            for (number, old) in &self.0 {
                // SAFETY: restore the exact previous disposition recorded above.
                unsafe {
                    libc::sigaction(*number, old, std::ptr::null_mut());
                }
            }
        }
    }
}

#[cfg(not(windows))]
pub fn read_line(line: &mut String) -> io::Result<usize> {
    io::stdin().read_line(line)
}
