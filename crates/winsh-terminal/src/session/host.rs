//! The Windows inbox console host drops APC packets. Microsoft's newer
//! redistributable forwards them. Keep its two signed files together, even
//! when running a self-updated binary or a throwaway development build.
use super::*;
use std::{fs, sync::Weak};
use windows_sys::Win32::{Foundation::FreeLibrary, System::LibraryLoader::*};

type Create = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> i32;
type Resize = unsafe extern "system" fn(HPCON, COORD) -> i32;
type Close = unsafe extern "system" fn(HPCON);

pub(super) struct Host {
    pub create: Create,
    pub resize: Resize,
    pub close: Close,
    library: Option<Library>,
}
struct Library {
    module: usize,
    directory: tempfile::TempDir,
}
impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: the last session has closed before we release the module.
        unsafe {
            FreeLibrary(self.module as _);
        }
        // ClosePseudoConsole signals the host asynchronously. Windows
        // won't unlink the executable until the host finishes exiting.
        let exe = self.directory.path().join("OpenConsole.exe");
        for _ in 0..20 {
            match fs::remove_file(&exe) {
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                    thread::sleep(Duration::from_millis(10))
                }
                _ => break,
            }
        }
    }
}

impl Host {
    pub fn graphics(&self) -> bool {
        self.library.is_some()
    }
}

pub(super) fn get() -> Arc<Host> {
    static HOST: Mutex<Weak<Host>> = Mutex::new(Weak::new());
    let mut slot = HOST.lock().unwrap();
    if let Some(host) = slot.upgrade() {
        return host;
    }
    let host = Arc::new(load().unwrap_or(Host {
        create: CreatePseudoConsole,
        resize: ResizePseudoConsole,
        close: ClosePseudoConsole,
        library: None,
    }));
    *slot = Arc::downgrade(&host);
    host
}

#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
fn load() -> Option<Host> {
    None
}

#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
fn load() -> Option<Host> {
    macro_rules! payload {
        ($arch:literal) => {
            (
                include_bytes!(concat!("../../../../windows/conpty/", $arch, "/conpty.dll")),
                include_bytes!(concat!(
                    "../../../../windows/conpty/",
                    $arch,
                    "/OpenConsole.exe"
                )),
            )
        };
    }
    #[cfg(target_arch = "aarch64")]
    let (dll, exe) = payload!("arm64");
    #[cfg(target_arch = "x86_64")]
    let (dll, exe) = payload!("x64");
    let dir = tempfile::Builder::new()
        .prefix("winsh-conpty-")
        .tempdir()
        .ok()?;
    let path = dir.path().join("conpty.dll");
    fs::write(&path, dll).ok()?;
    fs::write(dir.path().join("OpenConsole.exe"), exe).ok()?;
    fs::write(
        dir.path().join("LICENSE.txt"),
        include_bytes!("../../../../windows/conpty/LICENSE.txt"),
    )
    .ok()?;
    let path = wide(path.as_os_str()).ok()?;
    // SAFETY: absolute path inside a new directory, system-only dependency
    // search and the documented ConPTY export signatures. The Arc retains
    // the library for all uses of the resolved functions.
    unsafe {
        let module = LoadLibraryExW(path.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if module.is_null() {
            return None;
        }
        let lib = Library {
            module: module as usize,
            directory: dir,
        };
        macro_rules! resolve {
            ($name:literal,$ty:ty) => {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(GetProcAddress(
                    module,
                    concat!($name, "\0").as_ptr(),
                )?)
            };
        }
        Some(Host {
            create: resolve!("ConptyCreatePseudoConsole", Create),
            resize: resolve!("ConptyResizePseudoConsole", Resize),
            close: resolve!("ConptyClosePseudoConsole", Close),
            library: Some(lib),
        })
    }
}
