// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

// Tests diagnostics when `wpp_control_guids!()` is
// called with invalid keywords

use wpp::wpp_control_guids;

// Empty keyword list
wpp_control_guids!(Provider "ef9bb287-c7d3-47d2-92c0-9ea7d587c26c" {});

// Missing comma between keywords
wpp_control_guids!(Provider "8e93bb32-8706-4d7e-9b44-1226f7833d92" { General Io });


// Keywords with explicit value
wpp_control_guids!(Provider "8e93bb32-8706-4d7e-9b44-1226f7833d92" {
    General,
    Data = 4,
    Io,
});

// Duplicate keywords
wpp_control_guids!(Provider "0b89e2bf-16dd-4fe7-8dbd-e7faaaf62da6" { General, General });

// Too many keywords (no more than 32 allowed)
wpp_control_guids!(
    Provider "b58a6b2f-5279-4bf1-95db-2dc3b34b67a7" {
        K01, K02, K03, K04, K05, K06, K07, K08,
        K09, K10, K11, K12, K13, K14, K15, K16,
        K17, K18, K19, K20, K21, K22, K23, K24,
        K25, K26, K27, K28, K29, K30, K31, K32,
        K33
    }
);

fn main() {}
