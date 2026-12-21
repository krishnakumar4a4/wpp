// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

//! Outlined event emission shared across `trace!` call sites.
//!
//! Keeping field preparation, descriptor assembly, and ETW/IFR writes in a
//! `#[cold] #[inline(never)]` helper keeps `Prepared` stack buffers and
//! descriptor aggregates out of caller stack frames when tracing is disabled.

use core::mem;

use crate::{
    GUID,
    ProviderState,
    WppField,
    etw::{
        BorrowedDescriptor,
        DescriptorBlock,
        EVENT_DATA_DESCRIPTOR,
        EVENT_DATA_DESCRIPTOR_TYPE_RESERVED1,
        EVENT_DESCRIPTOR,
        PairBlock,
        event_data,
    },
};

/// Static per-trace-site metadata passed to [`write_event`].
#[doc(hidden)]
pub struct EventMeta {
    pub decode_guid: GUID,
    pub level: u8,
    pub keyword_bitmask: u64,
    pub etw_state: &'static ProviderState,
}

/// Recursive heterogeneous list of borrowed [`WppField`] references allowing
/// [`write_event`] to be shared across call sites with matching field types.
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

impl<H: WppField, T: FieldList> FieldList for (&H, T) {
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
/// * When `etw_enabled` is `true`, `meta.etw_state` must hold a valid, active
///   ETW registration handle.
/// * When the `ifr` feature is enabled, `auto_ctx` must either be null or point
///   to a live IFR auto-log context initialized by `start_ifr`.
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
            crate::etw::write(
                meta.etw_state.reg_handle(),
                &evt_desc,
                data.len() as u32,
                data.as_ptr(),
            );
        }
    }
    #[cfg(feature = "ifr")]
    if !auto_ctx.is_null() {
        unsafe {
            crate::ifr::write(
                auto_ctx,
                meta.level,
                meta.keyword_bitmask as u32,
                &meta.decode_guid,
                event_id,
                &data[1..],
            );
        }
    }
}
