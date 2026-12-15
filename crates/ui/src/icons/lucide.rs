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

// The weather conditions' icons that are Lucide's own.

// Lucide's `moon` in its earlier form.
pub const WEATHER_CLEAR_NIGHT: (&str, &str) = (
    "weather-clear-night",
    "v1 24 24;s2 M12 3C9.51 5.49 9.51 9.51 12 12C14.49 14.49 18.51 14.49 21 12C21 16.97 16.97 21 12 21C7.03 21 3 16.97 3 12C3 7.03 7.03 3 12 3Z",
);

// Lucide's `triangle-alert`, its arcs as cubics and its dot a filled circle.
pub const WEATHER_EXCEPTIONAL: (&str, &str) = (
    "weather-exceptional",
    "v1 24 24;s2 M21.73 18L13.73 4C13.37 3.37 12.71 2.99 11.99 2.99C11.27 2.99 10.61 3.37 10.25 4L2.25 18C1.89 18.62 1.89 19.39 2.25 20.01C2.62 20.63 3.28 21.01 4 21L20 21C20.71 21 21.37 20.62 21.73 20C22.09 19.38 22.09 18.62 21.73 18M12 9L12 13;d 12 17",
);

// Lucide's `sun`, moved 0.01 so its round caps come out the same on every platform's
// trigonometry (at 112 px they differed by a grey level on Linux).
pub const WEATHER_SUNNY: (&str, &str) = (
    "weather-sunny",
    "v1 24 24;s2 M16.01 12.01C16.01 14.22 14.22 16.01 12.01 16.01C9.8 16.01 8.01 14.22 8.01 12.01C8.01 9.8 9.8 8.01 12.01 8.01C14.22 8.01 16.01 9.8 16.01 12.01ZM12.01 2.01L12.01 4.01M12.01 20.01L12.01 22.01M4.94 4.94L6.35 6.35M17.67 17.67L19.08 19.08M2.01 12.01L4.01 12.01M20.01 12.01L22.01 12.01M6.35 17.67L4.94 19.08M19.08 4.94L17.67 6.35",
);

// Lucide's `wind`, its arcs as cubics and its numbers rounded.
pub const WEATHER_WINDY: (&str, &str) = (
    "weather-windy",
    "v1 24 24;s2 M17.7 7.7C18.5 6.92 19.73 6.78 20.69 7.34C21.66 7.9 22.13 9.04 21.86 10.12C21.58 11.2 20.62 11.97 19.5 12L2 12M9.6 4.6C10.24 3.95 11.23 3.81 12.02 4.27C12.81 4.72 13.2 5.65 12.96 6.53C12.72 7.41 11.91 8.01 11 8L2 8M12.6 19.4C13.24 20.05 14.23 20.19 15.02 19.73C15.81 19.28 16.2 18.35 15.96 17.47C15.72 16.59 14.91 15.99 14 16L2 16",
);
