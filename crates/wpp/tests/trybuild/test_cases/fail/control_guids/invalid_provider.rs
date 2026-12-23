// Copyright (c) Microsoft Corporation
// License: MIT OR Apache-2.0

// Tests diagnostics when `wpp_control_guids!()` is
// called with invalid provider names

use wpp::wpp_control_guids;

// Entirely empty
wpp_control_guids!();

// Missing provider name
wpp_control_guids!("319e6474-c35d-4178-b3c6-978989bbce3f" { General });

// Provider names that are invalid identifiers
wpp_control_guids!(123Provider "319e6474-c35d-4178-b3c6-978989bbce3f" { General });
wpp_control_guids!("ProviderA" "319e6474-c35d-4178-b3c6-978989bbce3f" { General });
wpp_control_guids!(Provider-A "319e6474-c35d-4178-b3c6-978989bbce3f" { General });

// Provider name that conflicts with a reserved symbol name
wpp_control_guids!(__wpp_ifr "9bb6bef5-9ede-4f27-9d2e-bec73d61feac" { General });
wpp_control_guids!(wpp_tracing "319e6474-c35d-4178-b3c6-978989bbce3f" { General });

// Duplicate provider names
wpp_control_guids!(
    ProviderA "60a00a15-1142-4a34-a373-e8d4d6e1d39b" { General }
    ProviderA "f8da4b3b-899c-4607-87be-f579baadecbc" { Data }
);

fn main() {}
