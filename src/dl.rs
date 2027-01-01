//! Libraries of the system, opened while the program runs. So it builds without their headers, and a computer that
//! lacks one of them still gets everything that does not need it.

use std::ffi::{CStr, CString, c_void};

/// Opens the first of these libraries that is there.
pub fn open(names: &[&str]) -> Result<*mut c_void, String> {
    let mut last = String::new();
    for name in names {
        let c = CString::new(*name).expect("no zero byte in a library's name");
        let lib = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if !lib.is_null() {
            return Ok(lib);
        }
        let e = unsafe { libc::dlerror() };
        last = if e.is_null() { format!("{name} is missing") } else { unsafe { CStr::from_ptr(e) }.to_string_lossy().into_owned() };
    }
    Err(last)
}

pub fn symbol(lib: *mut c_void, name: &str) -> *mut c_void {
    let c = CString::new(name).expect("no zero byte in a function's name");
    unsafe { libc::dlsym(lib, c.as_ptr()) }
}

/// Describes the functions of a library: `library! { pub Gbm from ["libgbm.so.1"] { fn gbm_create_device(fd: c_int) -> *mut c_void; } }`
/// makes `Gbm::get()`, which opens the library once and keeps it.
#[macro_export]
macro_rules! library {
    ($(#[$m:meta])* $vis:vis $name:ident from [$($file:literal),+] { $(fn $f:ident($($a:ident: $t:ty),* $(,)?) $(-> $r:ty)?;)* }) => {
        $(#[$m])*
        #[allow(non_snake_case)]
        $vis struct $name { $(pub $f: unsafe extern "C" fn($($t),*) $(-> $r)?),* }
        impl $name {
            $vis fn get() -> anyhow::Result<&'static $name> {
                static ONCE: std::sync::OnceLock<Result<$name, String>> = std::sync::OnceLock::new();
                const FILES: &[&str] = &[$($file),+];
                ONCE.get_or_init(|| {
                    let lib = $crate::dl::open(FILES)?;
                    Ok($name { $($f: {
                        let p = $crate::dl::symbol(lib, stringify!($f));
                        if p.is_null() { return Err(format!("{} has no {}", FILES[0], stringify!($f))); }
                        #[allow(clippy::missing_transmute_annotations)]
                        unsafe { std::mem::transmute(p) }
                    }),* })
                }).as_ref().map_err(|e| anyhow::anyhow!("{e}"))
            }
        }
    };
}
