// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0
//! IFR (In-Flight Recorder) support for WPP tracing - types, FFI and state.

use core::{
    mem,
    ptr,
    sync::atomic::{AtomicBool, AtomicPtr, AtomicU8, Ordering},
};

// -- IFR lifecycle states ----------------------------------------------------

pub const UNINITIALIZED: u8 = 0;
pub const INITIALIZING: u8 = 1;
pub const INITIALIZED: u8 = 2;

// -- IFR state ---------------------------------------------------------------

/// Runtime state for IFR (In-Flight Recorder).
///
/// Holds the auto-log context pointer and verbosity flag set by `start_ifr`
/// and used by `WppAutoLogTrace` to record trace events into the IFR circular
/// buffer.
#[doc(hidden)]
pub struct IfrState {
    pub auto_log_context: AtomicPtr<core::ffi::c_void>,
    pub verbose_enabled: AtomicBool,
    pub init_state: AtomicU8,
}

impl IfrState {
    pub const fn new() -> Self {
        Self {
            auto_log_context: AtomicPtr::new(ptr::null_mut()),
            verbose_enabled: AtomicBool::new(false),
            init_state: AtomicU8::new(UNINITIALIZED),
        }
    }

    /// Returns the IFR auto-log context pointer if IFR is active and accepts
    /// traces at `level` (`level < Level::Verbose || AutoLogVerboseEnabled`),
    /// or null otherwise.
    #[inline]
    pub fn auto_log_context(&self, level: u8) -> *mut core::ffi::c_void {
        let ctx = self.auto_log_context.load(Ordering::Acquire);
        if ctx.is_null() {
            return ptr::null_mut();
        }
        if level < crate::Level::Verbose.as_u8() || self.verbose_enabled.load(Ordering::Relaxed) {
            ctx
        } else {
            ptr::null_mut()
        }
    }
}

// Implemented only to please clippy
impl Default for IfrState {
    fn default() -> Self {
        Self::new()
    }
}

// -- WPP control block types -------------------------------------------------

#[repr(C)]
#[allow(non_snake_case)]
pub union WPP_PROJECT_CONTROL_BLOCK {
    pub Control: mem::ManuallyDrop<WPP_TRACE_CONTROL_BLOCK>,
    ReserveSpace: [u8; mem::size_of::<WPP_TRACE_CONTROL_BLOCK>()],
}

#[cfg(feature = "kernel_mode")]
#[repr(C)]
#[allow(non_snake_case)]
pub struct WPP_TRACE_CONTROL_BLOCK {
    Callback: Option<
        unsafe extern "C" fn(
            u8,
            *mut core::ffi::c_void,
            u32,
            *mut core::ffi::c_void,
            *mut core::ffi::c_void,
            *mut u32,
        ) -> u64,
    >,
    pub ControlGuid: *const crate::GUID,
    pub Next: *const WPP_TRACE_CONTROL_BLOCK,
    pub Logger: u64,
    RegistryPath: *mut core::ffi::c_void,
    pub FlagsLen: u8,
    pub Level: u8,
    Reserved: u16,
    pub Flags: [u32; 1],
    ReservedFlags: u32,
    pub RegHandle: u64,
    pub AutoLogContext: *mut core::ffi::c_void,
    pub AutoLogVerboseEnabled: u16,
    pub AutoLogAttachToMiniDump: u16,
}

#[cfg(feature = "kernel_mode")]
impl WPP_TRACE_CONTROL_BLOCK {
    #[doc(hidden)]
    pub const fn new(flags_len: u8) -> Self {
        Self {
            Callback: None,
            ControlGuid: ptr::null(),
            Next: ptr::null(),
            Logger: 0,
            RegistryPath: ptr::null_mut(),
            FlagsLen: flags_len,
            Level: 0,
            Reserved: 0,
            Flags: [0; 1],
            ReservedFlags: 0,
            RegHandle: 0,
            AutoLogContext: ptr::null_mut(),
            AutoLogVerboseEnabled: 0,
            AutoLogAttachToMiniDump: 0,
        }
    }
}

#[cfg(not(feature = "kernel_mode"))]
#[repr(C)]
#[allow(non_snake_case)]
pub struct WPP_TRACE_CONTROL_BLOCK {
    pub Next: *const WPP_TRACE_CONTROL_BLOCK,
    UmRegistrationHandle: u64,
    /// Union of `Logger` / `Win2kCb` / `Ptr` / `Cb` in the C definition.
    pub Logger: u64,
    pub FlagsLen: u8,
    pub Level: u8,
    Options: u16,
    pub Flags: [u32; 1],
    pub ControlGuid: *const crate::GUID,
    pub AutoLogContext: *mut core::ffi::c_void,
    pub AutoLogVerboseEnabled: u16,
    pub AutoLogAttachToMiniDump: u16,
}

#[cfg(not(feature = "kernel_mode"))]
impl WPP_TRACE_CONTROL_BLOCK {
    #[doc(hidden)]
    pub const fn new(flags_len: u8) -> Self {
        Self {
            Next: ptr::null(),
            UmRegistrationHandle: 0,
            Logger: 0,
            FlagsLen: flags_len,
            Level: 0,
            Options: 0,
            Flags: [0; 1],
            ControlGuid: ptr::null(),
            AutoLogContext: ptr::null_mut(),
            AutoLogVerboseEnabled: 0,
            AutoLogAttachToMiniDump: 0,
        }
    }
}

// -- IFR globals (expected by WinDbg / rcrdrkd) ------------------------------

// NOTE: These are declared in the generated code in the sample driver
// (via the macro) to avoid LTO bitcode issues with #[no_mangle] statics
// in the wpp library crate.

/// Driver object pointer stored for cleanup.
#[cfg(feature = "kernel_mode")]
static mut WPP_DRIVER_OBJ: *mut core::ffi::c_void = ptr::null_mut();

// -- FFI ---------------------------------------------------------------------

#[cfg_attr(
    all(feature = "ifr", feature = "kernel_mode"),
    link(name = "WppRecorder", kind = "dylib")
)]
#[cfg_attr(
    all(feature = "ifr", not(feature = "kernel_mode")),
    link(name = "WppRecorderUM", kind = "dylib")
)]
unsafe extern "C" {
    pub fn WppAutoLogStart(
        WppCb: *mut WPP_PROJECT_CONTROL_BLOCK,
        DrvObj: *mut core::ffi::c_void,
        RegPath: *const core::ffi::c_void,
    );

    #[cfg(feature = "kernel_mode")]
    pub fn WppAutoLogStop(WppCb: *mut WPP_PROJECT_CONTROL_BLOCK, DrvObj: *mut core::ffi::c_void);

    #[cfg(not(feature = "kernel_mode"))]
    pub fn WppAutoLogStop(WppCb: *mut WPP_PROJECT_CONTROL_BLOCK);

    #[doc(hidden)]
    pub fn WppAutoLogTrace(
        AutoLogContext: *mut core::ffi::c_void,
        MessageLevel: u8,
        MessageFlags: u32,
        MessageGuid: *mut core::ffi::c_void,
        MessageNumber: u16,
        ...
    ) -> i32;

    #[cfg(feature = "kernel_mode")]
    pub fn imp_WppRecorderReplay(
        WppCb: *mut core::ffi::c_void,
        WppTraceHandle: u64,
        EnableFlags: u32,
        EnableLevel: u8,
    );

    #[cfg(feature = "kernel_mode")]
    pub fn MmGetSystemRoutineAddress(
        SystemRoutineName: *mut core::ffi::c_void,
    ) -> *mut core::ffi::c_void;
}

#[cfg(feature = "ifr")]
mod dispatch {
    use core::{ffi::c_void, ptr};

    use super::WppAutoLogTrace;
    use crate::{GUID, etw::EVENT_DATA_DESCRIPTOR};

    // Generate each native call once, not once per trace site.
    macro_rules! writers {
        ($($name:ident: $n:literal),+) => {
            pub(crate) const MAX_SEGMENTS: usize = [$($n),+].len() - 1;

            /// # Safety
            /// `context` must be a live recorder and all segments readable during the call.
            #[doc(hidden)]
            #[inline]
            pub unsafe fn write(context: *mut c_void, level: u8, flags: u32, guid: &mut GUID,
                id: u16, segments: &[EVENT_DATA_DESCRIPTOR]) -> i32 {
                match segments.len() {
                    $($n => unsafe { $name(context, level, flags, guid, id,
                        segments.first_chunk::<$n>().unwrap()) },)+
                    _ => unreachable!("unsupported IFR segment count"),
                }
            }
            writers!(@impl []; $($name: $n),+);
        };
        (@impl [$($i:literal),*]; $name:ident: $n:literal $(, $next:ident: $rest:literal)*) => {
            #[inline(never)]
            unsafe fn $name(context: *mut c_void, level: u8, flags: u32, guid: &mut GUID,
                id: u16, _args: &[EVENT_DATA_DESCRIPTOR; $n]) -> i32 {
                unsafe { WppAutoLogTrace(context, level, flags, ptr::from_mut(guid).cast(), id,
                    $(_args[$i].Ptr as *const c_void, _args[$i].Size as usize,)*
                    ptr::null::<c_void>()) }
            }
            writers!(@impl [$($i,)* $n]; $($next: $rest),*);
        };
        (@impl [$($i:literal),*];) => {};
    }

    writers!(
        w0: 0, w1: 1, w2: 2, w3: 3, w4: 4, w5: 5, w6: 6, w7: 7, w8: 8,
        w9: 9, w10: 10, w11: 11, w12: 12, w13: 13, w14: 14, w15: 15, w16: 16,
        w17: 17, w18: 18, w19: 19, w20: 20, w21: 21, w22: 22, w23: 23, w24: 24,
        w25: 25, w26: 26, w27: 27, w28: 28, w29: 29, w30: 30, w31: 31, w32: 32
    );
}

#[cfg(feature = "ifr")]
pub(crate) use dispatch::MAX_SEGMENTS;
#[cfg(feature = "ifr")]
#[doc(hidden)]
pub use dispatch::write;

// -- Lifecycle: start / stop --------------------------------------------------

/// Starts IFR auto-log recording and stores the auto-log context in `IfrState`.
///
/// Control blocks must already have their `ControlGuid` and `Next` pointers
/// set before calling this function.
///
/// # Safety
///
/// * `control_blocks` must point to a valid linked list of
///   `WPP_PROJECT_CONTROL_BLOCK` with `ControlGuid` set on each block.
/// * For drivers, `driver_obj` must identify the native driver object and
///   remain valid through [`stop_ifr`]. `reg_path` must identify the native
///   registry-path descriptor, with its buffer valid during initialization.
/// * User-mode applications may pass null for both context pointers.
///   Kernel-mode initialization requires a driver context.
/// * Initialization and cleanup must be externally serialized.
/// * `ifr_state` must point to the IFR module's static `IfrState`.
/// * `global_control` must point to the `#[no_mangle]` static
///   `WPP_GLOBAL_Control`.
#[doc(hidden)]
pub unsafe fn start_ifr(
    control_blocks: *mut WPP_PROJECT_CONTROL_BLOCK,
    driver_obj: *mut core::ffi::c_void,
    reg_path: *const core::ffi::c_void,
    ifr_state: &IfrState,
    global_control: *mut *mut WPP_PROJECT_CONTROL_BLOCK,
) {
    unsafe {
        #[cfg(feature = "kernel_mode")]
        {
            WPP_DRIVER_OBJ = driver_obj;
        }
        *global_control = control_blocks;
        WppAutoLogStart(control_blocks, driver_obj, reg_path);
    }

    // Store verbosity before publishing `auto_log_context` with Release so
    // callers reading `auto_log_context` with Acquire observe it.
    let (ctx, verbose) = unsafe {
        let ctrl = &*(*control_blocks).Control;
        (ctrl.AutoLogContext, ctrl.AutoLogVerboseEnabled != 0)
    };
    ifr_state.verbose_enabled.store(verbose, Ordering::Relaxed);
    ifr_state.auto_log_context.store(ctx, Ordering::Release);
}

/// Stops IFR tracing. Called during driver unload.
///
/// # Safety
///
/// All tracing callers must have stopped, and no initialization or cleanup may
/// run concurrently. Any driver object supplied at initialization must remain
/// valid. `global_control` must point to the same `#[no_mangle]` static passed
/// to [`start_ifr`].
#[doc(hidden)]
pub unsafe fn stop_ifr(ifr_state: &IfrState, global_control: *mut *mut WPP_PROJECT_CONTROL_BLOCK) {
    // TODO: Unsetting the auto_log_context doesn't necessarily mean the
    // ongoing operations are complete. It only means only new ops cannot be
    // started. Handle ongoing ops. Does WppAutoLogStop ensure ongoing
    // operations are completed?
    ifr_state
        .auto_log_context
        .store(ptr::null_mut(), Ordering::Release);
    ifr_state.verbose_enabled.store(false, Ordering::Relaxed);
    unsafe {
        let cb = *global_control;
        if !cb.is_null() {
            #[cfg(feature = "kernel_mode")]
            {
                WppAutoLogStop(cb, WPP_DRIVER_OBJ);
            }
            #[cfg(not(feature = "kernel_mode"))]
            {
                WppAutoLogStop(cb);
            }
            *global_control = ptr::null_mut();

            #[cfg(feature = "kernel_mode")]
            {
                WPP_DRIVER_OBJ = ptr::null_mut();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::Ordering;

    use super::IfrState;
    use crate::Level;

    #[test]
    fn auto_log_context_filters_verbose_unless_enabled() {
        let state = IfrState::new();
        for level in [
            Level::Critical,
            Level::Error,
            Level::Warning,
            Level::Info,
            Level::Verbose,
        ] {
            assert!(state.auto_log_context(level.as_u8()).is_null());
        }

        let mut dummy = 0u8;
        let ctx = (&raw mut dummy).cast();
        state.auto_log_context.store(ctx, Ordering::Release);

        for level in [Level::Critical, Level::Error, Level::Warning, Level::Info] {
            assert_eq!(state.auto_log_context(level.as_u8()), ctx);
        }
        assert!(state.auto_log_context(Level::Verbose.as_u8()).is_null());

        state.verbose_enabled.store(true, Ordering::Relaxed);
        assert_eq!(state.auto_log_context(Level::Verbose.as_u8()), ctx);
    }
}
