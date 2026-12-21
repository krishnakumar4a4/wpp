// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

// Tests diagnostics when `wpp_control_guids!()` is
// called with invalid GUIDs

use wpp::wpp_control_guids;

// Non-guid
wpp_control_guids!(Provider "12345" { General });

// Guid with non-hex chars
wpp_control_guids!(Provider "bcb40142-556c-4a10-8862-645dc5db128z" { General });

// Guid without quotes
wpp_control_guids!(Provider c19d02eb-52ca-4db5-a894-0a0f935d7700 { General });

// Duplicate guids
wpp_control_guids!(
    First "5404c8bb-dffe-493a-82e7-46adcf7f7eb8" { General }
    Second "5404C8BB-DFFE-493A-82E7-46ADCF7F7EB8" { General }
);

fn main() {}
