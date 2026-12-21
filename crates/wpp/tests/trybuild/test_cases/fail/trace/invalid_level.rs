// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

// Tests diagnostics when `trace!()` is called
// with invalid level

#![feature(codeview_annotation, core_os)]

use wpp::{Level, trace, wpp_control_guids};

wpp_control_guids!(
    Provider "5e66fb37-ba9a-47ed-b889-24f74ae30b10" { General }
);

fn main() {
    use Provider::Keyword::General;

    let level = Level::Info;

    trace!(General, "Missing level {}", 42u32);
    trace!(1, General, "Number instead of level {}", 42u32);
    trace!(General, General, "Keyword instead of level {}", 42u32);
    trace!(level, General, "Value instead of level {}", 42u32);
    trace!(unknown, General, "Unknown variable instead of level {}", 42u32);
}
