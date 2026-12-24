//! Minimal C ABI from libmpv 2.7 client.h. All calls except wake run on one worker.
use super::Result;
use std::{
    ffi::{CStr, CString, c_char, c_void},
    ptr,
    thread::Thread,
};
use windows::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::*,
    },
    core::{HSTRING, PCSTR},
};

type Handle = *mut c_void;
struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: load acquired one module reference and all clients have terminated.
        unsafe {
            let _ = FreeLibrary(self.0);
        }
    }
}

#[repr(C)]
struct Event {
    id: i32,
    error: i32,
    userdata: u64,
    data: *mut c_void,
}

pub struct Client {
    ctx: Handle,
    option: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> i32,
    init: unsafe extern "C" fn(Handle) -> i32,
    command: unsafe extern "C" fn(Handle, *const *const c_char) -> i32,
    property: unsafe extern "C" fn(Handle, *const c_char) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_void),
    wait: unsafe extern "C" fn(Handle, f64) -> *const Event,
    error: unsafe extern "C" fn(i32) -> *const c_char,
    terminate: unsafe extern "C" fn(Handle),
    _worker: Box<Thread>,
    _library: Library,
}

unsafe extern "C" fn wake(data: Handle) {
    // SAFETY: the boxed Thread stays pinned until mpv_terminate_destroy returns.
    unsafe {
        (&*data.cast::<Thread>()).unpark();
    }
}

impl Client {
    pub fn new() -> Result<Self> {
        let file = std::env::current_exe()?.with_file_name("libmpv-2.dll");
        // SAFETY: load the pinned DLL by absolute path, restricting dependency
        // search to its directory and System32. Symbols match client.h below.
        unsafe {
            let library = Library(LoadLibraryExW(
                &HSTRING::from(file.as_os_str()),
                None,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )?);
            #[cfg(feature = "profile")]
            super::profile::snapshot("loaded", false);
            macro_rules! symbol {
                ($name:literal,$signature:ty) => {{
                    let name = concat!("mpv_", $name, "\0");
                    let address = GetProcAddress(library.0, PCSTR(name.as_ptr()))
                        .ok_or("missing libmpv entry point")?;
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $signature>(address)
                }};
            }
            let version = symbol!("client_api_version", unsafe extern "C" fn() -> u32)();
            if version != 0x20007 {
                return Err(format!("expected libmpv client API 2.7, found {version:#x}").into());
            }
            let create = symbol!("create", unsafe extern "C" fn() -> Handle);
            let register = symbol!(
                "set_wakeup_callback",
                unsafe extern "C" fn(Handle, unsafe extern "C" fn(Handle), Handle)
            );
            let mut client = Self {
                ctx: ptr::null_mut(),
                option: symbol!(
                    "set_option_string",
                    unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> i32
                ),
                init: symbol!("initialize", unsafe extern "C" fn(Handle) -> i32),
                command: symbol!(
                    "command",
                    unsafe extern "C" fn(Handle, *const *const c_char) -> i32
                ),
                property: symbol!(
                    "get_property_string",
                    unsafe extern "C" fn(Handle, *const c_char) -> *mut c_char
                ),
                free: symbol!("free", unsafe extern "C" fn(*mut c_void)),
                wait: symbol!(
                    "wait_event",
                    unsafe extern "C" fn(Handle, f64) -> *const Event
                ),
                error: symbol!("error_string", unsafe extern "C" fn(i32) -> *const c_char),
                terminate: symbol!("terminate_destroy", unsafe extern "C" fn(Handle)),
                _worker: Box::new(std::thread::current()),
                _library: library,
            };
            client.ctx = create();
            if client.ctx.is_null() {
                return Err("mpv_create failed".into());
            }
            register(
                client.ctx,
                wake,
                std::ptr::from_mut(&mut *client._worker).cast(),
            );
            Ok(client)
        }
    }
    fn check(&self, code: i32, operation: &str) -> Result<()> {
        if code < 0 {
            // SAFETY: mpv_error_string returns a static terminated description.
            let message = unsafe { CStr::from_ptr((self.error)(code)) }.to_string_lossy();
            return Err(format!("{operation}: {message}").into());
        }
        Ok(())
    }
    pub fn option(&self, key: &str, value: &str) -> Result<()> {
        let (k, v) = (CString::new(key)?, CString::new(value)?);
        // SAFETY: both strings are retained for the synchronous call.
        self.check(
            unsafe { (self.option)(self.ctx, k.as_ptr(), v.as_ptr()) },
            key,
        )
    }
    pub fn initialize(&self) -> Result<()> {
        // SAFETY: called once on a live, configured client.
        self.check(unsafe { (self.init)(self.ctx) }, "initialize")
    }
    pub fn command(&self, args: &[&str]) -> Result<()> {
        let strings = args
            .iter()
            .map(|s| CString::new(*s))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut pointers: Vec<_> = strings.iter().map(|s| s.as_ptr()).collect();
        pointers.push(ptr::null());
        // SAFETY: the array and strings outlive the command and end with null.
        self.check(
            unsafe { (self.command)(self.ctx, pointers.as_ptr()) },
            args[0],
        )
    }
    pub fn get(&self, key: &CStr) -> Option<String> {
        // SAFETY: copy the allocation before releasing it through the matching DLL.
        unsafe {
            let value = (self.property)(self.ctx, key.as_ptr());
            if value.is_null() {
                return None;
            }
            let text = CStr::from_ptr(value).to_string_lossy().into_owned();
            (self.free)(value.cast());
            Some(text)
        }
    }
    pub fn event(&self) -> i32 {
        // SAFETY: the event is valid until the next wait on this worker.
        unsafe { (*(self.wait)(self.ctx, 0.0)).id }
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        if !self.ctx.is_null() {
            // SAFETY: sole client, destroyed before the callback context and DLL.
            unsafe { (self.terminate)(self.ctx) }
        }
    }
}
