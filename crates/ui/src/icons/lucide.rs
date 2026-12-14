//! Icons taken from Lucide (https://lucide.dev), under the ISC licence in
//! `crates/ui/LICENSE-lucide.txt`. The paths are converted to our normalised form, with arcs as
//! cubics. Each icon is a `(name, path data)` entry; where our name differs from Lucide's, a
//! comment gives Lucide's. The icons we drew ourselves are in the parent module.

pub const PLUS: (&str, &str) = ("plus", "v1 24 24;s2 M5 12L19 12M12 5L12 19");

pub const MINUS: (&str, &str) = ("minus", "v1 24 24;s2 M5 12L19 12");

// Lucide's `lightbulb`.
pub const BULB: (&str, &str) = (
    "bulb",
    "v1 24 24;s2 M15 14C15.2 13 15.7 12.3 16.5 11.5C17.5 10.6 18 9.3 18 8C18 4.69 15.31 2 12 2C8.69 2 6 4.69 6 8C6 9 6.2 10.2 7.5 11.5C8.2 12.2 8.8 13 9 14M9 18L15 18M10 22L14 22",
);

pub const CHECK: (&str, &str) = ("check", "v1 24 24;s2 M20 6L9 17L4 12");

pub const CLOUD_OFF: (&str, &str) = (
    "cloud-off",
    "v1 24 24;s2 M2 2L22 22M5.78 5.78C2.91 7.27 1.43 10.52 2.2 13.66C2.96 16.79 5.77 19 9 19L17.5 19C17.94 19 18.38 18.94 18.81 18.81M21.53 16.5C22.22 15.1 22.15 13.45 21.32 12.13C20.5 10.8 19.06 10 17.5 10L15.71 10C14.93 7.39 12.7 5.46 10 5.07",
);

// Lucide's `download`, its corner arcs as cubics.
pub const DOWNLOAD: (&str, &str) = (
    "download",
    "v1 24 24;s2 M21 15L21 19C21 20.1 20.1 21 19 21L5 21C3.9 21 3 20.1 3 19L3 15M7 10L12 15L17 10M12 15L12 3",
);
