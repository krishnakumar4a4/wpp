// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

//! Thin wrappers around ETW APIs.
//!
//! When the `kernel_mode` feature is enabled, binds to the kernel-mode
//! `Etw*` functions. Otherwise, binds to the user-mode `Event*` functions
//! from `onecore_apiset`.

use core::{marker::PhantomData, mem, slice};

use crate::GUID;

/// ETW event descriptor.
#[repr(C)]
#[allow(non_snake_case)]
pub struct EVENT_DESCRIPTOR {
    pub Id: u16,
    pub Version: u8,
    pub Channel: u8,
    pub Level: u8,
    pub Opcode: u8,
    pub Task: u16,
    pub Keyword: u64,
}

/// ETW event data descriptor — points to one event field's data.
#[repr(C)]
#[allow(non_snake_case)]
pub struct EVENT_DATA_DESCRIPTOR {
    pub Ptr: usize,
    pub Size: u32,
    pub Reserved: u32,
}

/// Lifetime-bound ETW/IFR event data descriptor pointing to a borrowed byte
/// slice.
#[repr(transparent)]
pub struct BorrowedDescriptor<'a>(EVENT_DATA_DESCRIPTOR, PhantomData<&'a [u8]>);

impl<'a> BorrowedDescriptor<'a> {
    #[inline]
    pub fn new(bytes: &'a [u8]) -> Self {
        Self(
            EVENT_DATA_DESCRIPTOR {
                Ptr: bytes.as_ptr() as usize,
                Size: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
                Reserved: 0,
            },
            PhantomData,
        )
    }
}

/// Composable `#[repr(C)]` pair of descriptor blocks with zero inter-field
/// padding.
#[doc(hidden)]
#[repr(C)]
pub struct PairBlock<A, B>(pub A, pub B);

// Sealed so `event_data` can soundly cast `EventData<B>` to a contiguous
// `&[EVENT_DATA_DESCRIPTOR]` while keeping `WppField` a safe trait for
// downstream implementors.
// TODO: Generalize `[BorrowedDescriptor<'_>; 0/1/2]` to `impl<const N: usize>`
// if custom `WppField` implementations need 3+ segments.
mod sealed {
    pub trait Block {}
    impl Block for [super::BorrowedDescriptor<'_>; 0] {}
    impl Block for [super::BorrowedDescriptor<'_>; 1] {}
    impl Block for [super::BorrowedDescriptor<'_>; 2] {}
    impl<A: Block, B: Block> Block for super::PairBlock<A, B> {}
}

/// Sealed descriptor block returned by [`crate::WppField::descriptors`].
pub trait DescriptorBlock: sealed::Block {}
impl DescriptorBlock for [BorrowedDescriptor<'_>; 0] {}
impl DescriptorBlock for [BorrowedDescriptor<'_>; 1] {}
impl DescriptorBlock for [BorrowedDescriptor<'_>; 2] {}
impl<A: DescriptorBlock, B: DescriptorBlock> DescriptorBlock for PairBlock<A, B> {}

/// # Safety
/// `T` must be a `repr(C)` aggregate of one decode descriptor followed only by
/// `DescriptorBlock`s. These all have descriptor alignment and no inter-field
/// padding.
#[doc(hidden)]
#[inline]
pub unsafe fn event_data<T>(data: &T) -> &[EVENT_DATA_DESCRIPTOR] {
    // Compile-time layout and segment-count guards:
    // - 128 matches ETW's `MAX_EVENT_DATA_DESCRIPTORS` (`evntprov.h`),
    //   including the leading decode-GUID descriptor.
    // - 32 (`ifr::MAX_SEGMENTS`) matches `ifr::write`'s fixed-arity
    //   `WppAutoLogTrace` trampolines (not an OS segment limit).
    let count = const {
        assert!(mem::align_of::<T>() == mem::align_of::<EVENT_DATA_DESCRIPTOR>());
        assert!(mem::size_of::<T>().is_multiple_of(mem::size_of::<EVENT_DATA_DESCRIPTOR>()));
        let count = mem::size_of::<T>() / mem::size_of::<EVENT_DATA_DESCRIPTOR>();
        assert!(count <= 128, "ETW events support at most 128 descriptors");
        #[cfg(feature = "ifr")]
        assert!(
            count <= 1 + crate::ifr::MAX_SEGMENTS,
            "WPP IFR events support at most 32 payload segments"
        );
        count
    };
    unsafe { slice::from_raw_parts(core::ptr::from_ref(data).cast(), count) }
}

/// Static per-trace-site metadata passed to [`write_event`].
#[doc(hidden)]
pub struct EventMeta {
    pub decode_guid: GUID,
    pub level: u8,
    pub keyword_bitmask: u64,
    pub etw_state: &'static crate::ProviderState,
}

/// Recursive heterogeneous list of borrowed [`crate::WppField`] references
/// allowing [`write_event`] to be shared across call sites with matching field
/// types.
#[doc(hidden)]
pub trait FieldList {
    type Prepared;

    fn prepare(&self) -> Self::Prepared;

    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a;
}

impl FieldList for () {
    type Prepared = ();

    #[inline]
    fn prepare(&self) {}

    #[inline]
    fn descriptors<'a>(&'a self, _: &'a ()) -> impl DescriptorBlock + 'a {
        [] as [BorrowedDescriptor<'a>; 0]
    }
}

impl<H: crate::WppField, T: FieldList> FieldList for (&H, T) {
    type Prepared = (H::Prepared, T::Prepared);

    #[inline]
    fn prepare(&self) -> Self::Prepared {
        (self.0.prepare(), self.1.prepare())
    }

    #[inline]
    fn descriptors<'a>(&'a self, prepared: &'a Self::Prepared) -> impl DescriptorBlock + 'a {
        PairBlock(
            self.0.descriptors(&prepared.0),
            self.1.descriptors(&prepared.1),
        )
    }
}

/// Shared cold write helper invoked by `trace!` when ETW or IFR is enabled.
///
/// Outlining preparation and descriptor construction into this `#[cold]`
/// `#[inline(never)]` function keeps `Prepared` buffers and descriptor arrays
/// out of caller stack frames while deduplicating codegen across trace sites
/// with identical field types.
///
/// # Safety
///
/// When `ifr` is enabled, `auto_ctx` must either be null or point to a live
/// IFR auto-log context initialized by `start_ifr`.
#[doc(hidden)]
#[cold]
#[inline(never)]
pub unsafe fn write_event<F: FieldList>(
    meta: &'static EventMeta,
    etw_enabled: bool,
    #[cfg(feature = "ifr")] auto_ctx: *mut core::ffi::c_void,
    event_id: u16,
    fields: F,
) {
    let prepared = fields.prepare();
    // Lays out the decode-GUID descriptor directly before `B` with no padding
    // so `event_data` can view the aggregate as one contiguous descriptor
    // slice.
    #[repr(C)]
    struct EventData<B: DescriptorBlock>(EVENT_DATA_DESCRIPTOR, B);
    let blocks = EventData(
        EVENT_DATA_DESCRIPTOR {
            Ptr: core::ptr::from_ref(&meta.decode_guid) as usize,
            Size: mem::size_of::<GUID>() as u32,
            Reserved: EVENT_DATA_DESCRIPTOR_TYPE_RESERVED1,
        },
        fields.descriptors(&prepared),
    );
    let data = unsafe { event_data(&blocks) };
    if etw_enabled {
        let evt_desc = EVENT_DESCRIPTOR {
            Id: event_id,
            Version: 0,
            Channel: 0,
            Level: meta.level,
            Opcode: 0,
            Task: 0,
            Keyword: meta.keyword_bitmask,
        };
        unsafe {
            write(
                meta.etw_state.reg_handle(),
                &evt_desc,
                data.len() as u32,
                data.as_ptr(),
            );
        }
    }
    #[cfg(feature = "ifr")]
    if !auto_ctx.is_null() {
        let mut ifr_guid = meta.decode_guid;
        unsafe {
            crate::ifr::write(
                auto_ctx,
                meta.level,
                meta.keyword_bitmask as u32,
                &mut ifr_guid,
                event_id,
                &data[1..],
            );
        }
    }
}

/// `EVENT_DATA_DESCRIPTOR.Type` value marking a descriptor as the per-event
/// decode GUID (RS name: `EVENT_DATA_DESCRIPTOR_TYPE_DECODE_GUID`; servicing
/// name: `EVENT_DATA_DESCRIPTOR_TYPE_RESERVED1`).
///
/// The `Type` field is the low byte of the `Reserved` union, so setting the
/// whole `Reserved` word to this value tags the descriptor's `Ptr`/`Size` as a
/// `GUID` used for TMF decode lookup rather than as event payload. Requires the
/// provider to have opted in via [`enable_modern_wpp`] (which sets
/// `EventProviderUseDescriptorType`).
pub const EVENT_DATA_DESCRIPTOR_TYPE_RESERVED1: u32 = 4;

/// Enable callback function pointer type.
type EnableCallback = Option<
    unsafe extern "system" fn(
        source_id: *const GUID,
        control_code: u32,
        level: u8,
        match_any_keyword: u64,
        match_all_keyword: u64,
        filter_data: *const core::ffi::c_void,
        callback_context: *mut core::ffi::c_void,
    ),
>;

// ── FFI declarations ────────────────────────────────────────────────────────

#[cfg(feature = "kernel_mode")]
unsafe extern "system" {
    fn EtwRegister(
        ProviderId: *const GUID,
        EnableCallback: EnableCallback,
        CallbackContext: *mut core::ffi::c_void,
        RegHandle: *mut u64,
    ) -> u32;

    fn EtwWriteTransfer(
        RegHandle: u64,
        EventDescriptor: *const EVENT_DESCRIPTOR,
        ActivityId: Option<&[u8; 16]>,
        RelatedActivityId: Option<&[u8; 16]>,
        UserDataCount: u32,
        UserData: *const EVENT_DATA_DESCRIPTOR,
    ) -> u32;

    fn EtwUnregister(RegHandle: u64) -> u32;

    fn EtwSetInformation(
        RegHandle: u64,
        InformationClass: u32,
        EventInformation: *const core::ffi::c_void,
        InformationLength: u32,
    ) -> u32;
}

#[cfg(not(feature = "kernel_mode"))]
#[link(name = "onecore_apiset")]
unsafe extern "system" {
    fn EventRegister(
        ProviderId: *const GUID,
        EnableCallback: EnableCallback,
        CallbackContext: *mut core::ffi::c_void,
        RegHandle: *mut u64,
    ) -> u32;

    fn EventWriteTransfer(
        RegHandle: u64,
        EventDescriptor: *const EVENT_DESCRIPTOR,
        ActivityId: Option<&[u8; 16]>,
        RelatedActivityId: Option<&[u8; 16]>,
        UserDataCount: u32,
        UserData: *const EVENT_DATA_DESCRIPTOR,
    ) -> u32;

    fn EventUnregister(RegHandle: u64) -> u32;

    fn EventSetInformation(
        RegHandle: u64,
        InformationClass: u32,
        EventInformation: *const core::ffi::c_void,
        InformationLength: u32,
    ) -> u32;
}

// ── Unified aliases ─────────────────────────────────────────────────────────

#[cfg(feature = "kernel_mode")]
use self::{
    EtwRegister as event_register,
    EtwSetInformation as event_set_information,
    EtwUnregister as event_unregister,
    EtwWriteTransfer as event_write,
};
#[cfg(not(feature = "kernel_mode"))]
use self::{
    EventRegister as event_register,
    EventSetInformation as event_set_information,
    EventUnregister as event_unregister,
    EventWriteTransfer as event_write,
};

// ── Public wrappers ─────────────────────────────────────────────────────────

/// Register an ETW provider.
///
/// # Safety
///
/// `provider_id` must point to a valid GUID. If `callback` is `Some`,
/// `callback_context` must remain valid for the lifetime of the registration.
pub unsafe fn register(
    provider_id: &GUID,
    callback: EnableCallback,
    callback_context: *mut core::ffi::c_void,
) -> (u32, u64) {
    let mut handle: u64 = 0;
    let status = unsafe { event_register(provider_id, callback, callback_context, &mut handle) };
    (status, handle)
}

/// Write an ETW event.
///
/// # Safety
///
/// `handle` must be a valid registration handle. `event_descriptor` and
/// `data` (if non-null) must point to valid memory.
pub unsafe fn write(
    handle: u64,
    event_descriptor: *const EVENT_DESCRIPTOR,
    count: u32,
    data: *const EVENT_DATA_DESCRIPTOR,
) -> u32 {
    unsafe { event_write(handle, event_descriptor, None, None, count, data) }
}

/// Unregister an ETW provider.
///
/// # Safety
///
/// `handle` must be a valid registration handle that has not already
/// been unregistered.
pub unsafe fn unregister(handle: u64) -> u32 {
    unsafe { event_unregister(handle) }
}

/// Marks a registered provider as a ModernWpp (WPPv3) trace-message provider.
///
/// This corresponds to `EtwSetInformation(RegHandle, EventProviderSetReserved2,
/// NULL, 0)`. It requests that the kernel:
///
/// * stamp `EVENT_HEADER_FLAG_RESERVED1` on every event written by this
///   provider, so the trace decoder routes the (Crimson) events to the WPP/TMF
///   decode path, and
/// * track the binary's **DebugId** (PDB signature) so the decoder can locate
///   the PDB that carries the WPPv1 `TMF:`/`TMC:` annotations.
///
/// It additionally sets `EventProviderUseDescriptorType`, so that the kernel
/// honours `EVENT_DATA_DESCRIPTOR.Type`. This is required for the per-module
/// decode-GUID model (Option B): each event prepends a descriptor of type
/// [`EVENT_DATA_DESCRIPTOR_TYPE_RESERVED1`] carrying the module's decode GUID,
/// which the kernel copies into `EventHeader.ProviderId` (with
/// `EVENT_HEADER_FLAG_DECODE_GUID`). The decoder then looks up that module's
/// TMF under the decode GUID — decoupled from the provider control GUID used
/// for registration and enablement.
///
/// This is best-effort: on kernels without `Feature_ModernWpp`, the call
/// returns a failure status (e.g. `STATUS_INVALID_DEVICE_REQUEST`) and the
/// caller should ignore it — the driver still loads, only PDB/TMF decoding of
/// these events is unavailable. The returned status is that of the primary
/// `EventProviderSetReserved2` call.
///
/// # Safety
///
/// `handle` must be a valid registration handle that has not been unregistered.
pub unsafe fn enable_modern_wpp(handle: u64) -> u32 {
    // EVENT_INFO_CLASS::EventProviderSetReserved2 (a.k.a.
    // EventProviderTraceMessage). Not present in the public SDK enum (which
    // ends at EventProviderUseDescriptorType = 3 / MaxEventInfo = 4); defined
    // by the ModernWpp-capable OS.
    const EVENT_INFO_CLASS_SET_RESERVED2: u32 = 4;
    // EVENT_INFO_CLASS::EventProviderUseDescriptorType — honour
    // `EVENT_DATA_DESCRIPTOR.Type` so the leading RESERVED1 descriptor is
    // treated as the decode GUID (metadata) instead of event payload.
    const EVENT_INFO_CLASS_USE_DESCRIPTOR_TYPE: u32 = 3;

    let status = unsafe {
        event_set_information(handle, EVENT_INFO_CLASS_SET_RESERVED2, core::ptr::null(), 0)
    };

    let use_descriptor_type: u8 = 1; // BOOLEAN TRUE
    let _ = unsafe {
        event_set_information(
            handle,
            EVENT_INFO_CLASS_USE_DESCRIPTOR_TYPE,
            &use_descriptor_type as *const u8 as *const core::ffi::c_void,
            core::mem::size_of::<u8>() as u32,
        )
    };

    status // TODO: use general purpose NTSTATUS here, can we make use of windows-result?
}
