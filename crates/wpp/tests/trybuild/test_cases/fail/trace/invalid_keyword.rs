// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

// Tests diagnostics when `trace!()` is called
// with invalid keywords

#![feature(codeview_annotation, core_os)]

use wpp::{Level, trace, wpp_control_guids};

wpp_control_guids!(
    Provider "05305ec3-4ac6-4e55-a7a8-5946ecb3482d" { General }
);

fn main() {
    let keyword = Provider::Keyword::General;

    trace!(Level::Info, "Missing keyword {}", 42u32);
    trace!(Level::Info, 1, "Number instead of a keyword {}", 42u32);
    trace!(Level::Info, Level::Info, "Level instead of keyword {}", 42u32);
    trace!(Level::Info, keyword, "Value instead of keyword {}", 42u32);
    trace!(Level::Info, unknown, "Unknown variable instead of keyword {}", 42u32);
}
