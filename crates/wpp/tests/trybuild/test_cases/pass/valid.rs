// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

// Tests that no diagnostics are emitted
// when our macros are used with valid args

#![feature(codeview_annotation, core_os)]

use wpp::{Level, WppField, trace, wpp_control_guids};

wpp_control_guids!(
    ProviderA "71d70337-14c7-4016-8dba-3092ac3c4d9c" { General }

    ProviderB "b58a6b2f-5279-4bf1-95db-2dc3b34b67a7" {
        // 32 keywords are valid (32 is the maximum allowed)
        K01, K02, K03, K04, K05, K06, K07, K08,
        K09, K10, K11, K12, K13, K14, K15, K16,
        K17, K18, K19, K20, K21, K22, K23, K24,
        K25, K26, K27, K28, K29, K30, K31, K32,
    }
);

#[derive(WppField)]
#[repr(u8)]
enum State {
    NotStarted,
    InProgress,
    Ready,
}

fn main() {
    use ProviderA::Keyword::General;

    let str_val = String::from("Hello");

    // Valid format string
    trace!(
        Level::Info,
        General,
        "Data: {}, {}, {}, {}",
        42u32,
        1.5,
        &str_val,
        State::Ready
    );
}
