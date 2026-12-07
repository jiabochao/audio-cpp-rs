use std::ffi::{CStr, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use crate::sys;

/// Severity level of an internal audio.cpp or ggml log message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LogLevel {
    None,
    Debug,
    Info,
    Warn,
    Error,
    /// Continuation of the previous log message.
    Cont,
    /// A level this version of the bindings does not know about.
    Other(u32),
}

impl LogLevel {
    fn from_raw(raw: sys::audiocpp_log_level) -> Self {
        match raw {
            sys::AUDIOCPP_LOG_LEVEL_NONE => Self::None,
            sys::AUDIOCPP_LOG_LEVEL_DEBUG => Self::Debug,
            sys::AUDIOCPP_LOG_LEVEL_INFO => Self::Info,
            sys::AUDIOCPP_LOG_LEVEL_WARN => Self::Warn,
            sys::AUDIOCPP_LOG_LEVEL_ERROR => Self::Error,
            sys::AUDIOCPP_LOG_LEVEL_CONT => Self::Cont,
            other => Self::Other(other as u32),
        }
    }
}

type LogCallback = Arc<dyn Fn(LogLevel, &str) + Send + Sync>;

static LOG_CALLBACK: RwLock<Option<LogCallback>> = RwLock::new(None);
static LOG_SET_LOCK: Mutex<()> = Mutex::new(());

unsafe extern "C" fn log_trampoline(level: sys::audiocpp_log_level, text: *const c_char, _user_data: *mut c_void) {
    let callback = LOG_CALLBACK.read().unwrap_or_else(PoisonError::into_inner).clone();
    let Some(callback) = callback else { return };
    let message = if text.is_null() {
        std::borrow::Cow::Borrowed("")
    } else {
        // SAFETY: audio.cpp passes a NUL-terminated C string valid for the duration of the callback.
        unsafe { CStr::from_ptr(text) }.to_string_lossy()
    };
    let level = LogLevel::from_raw(level);
    // Never unwind across the C FFI boundary.
    let _ = catch_unwind(AssertUnwindSafe(|| callback(level, &message)));
}

/// Registers a global callback for internal audio.cpp and ggml log messages,
/// replacing the default `stderr` output and any previously installed callback.
pub fn set_log_callback<F>(callback: F)
where
    F: Fn(LogLevel, &str) + Send + Sync + 'static,
{
    let _guard = LOG_SET_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    *LOG_CALLBACK.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(callback));
    // SAFETY: `log_trampoline` has the required C ABI signature and reads from `LOG_CALLBACK`.
    unsafe { sys::audiocpp_log_set(Some(log_trampoline), ptr::null_mut()) };
}

/// Restores audio.cpp's default `stderr` logging behavior and drops any
/// previously installed callback.
pub fn clear_log_callback() {
    let _guard = LOG_SET_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    // SAFETY: passing NULL restores default stderr logging.
    unsafe { sys::audiocpp_log_set(None, ptr::null_mut()) };
    *LOG_CALLBACK.write().unwrap_or_else(PoisonError::into_inner) = None;
}
