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

// Lucide's `circle`, its arcs as cubics.
pub const CIRCLE: (&str, &str) = (
    "circle",
    "v1 24 24;s2 M22 12C22 17.52 17.52 22 12 22C6.48 22 2 17.52 2 12C2 6.48 6.48 2 12 2C17.52 2 22 6.48 22 12Z",
);

pub const CLOUD_OFF: (&str, &str) = (
    "cloud-off",
    "v1 24 24;s2 M2 2L22 22M5.78 5.78C2.91 7.27 1.43 10.52 2.2 13.66C2.96 16.79 5.77 19 9 19L17.5 19C17.94 19 18.38 18.94 18.81 18.81M21.53 16.5C22.22 15.1 22.15 13.45 21.32 12.13C20.5 10.8 19.06 10 17.5 10L15.71 10C14.93 7.39 12.7 5.46 10 5.07",
);

// Lucide's `download`, its corner arcs as cubics.
pub const DOWNLOAD: (&str, &str) = (
    "download",
    "v1 24 24;s2 M21 15L21 19C21 20.1 20.1 21 19 21L5 21C3.9 21 3 20.1 3 19L3 15M7 10L12 15L17 10M12 15L12 3",
);

// Lucide's `cooking-pot`, its arcs as cubics.
pub const COOKING_POT: (&str, &str) = (
    "cooking-pot",
    "v1 24 24;s2 M2 12L22 12M20 12L20 20C20 21.105 19.105 22 18 22L6 22C4.895 22 4 21.105 4 20L4 12M4 8L20 4M8.86 6.78L8.41 4.97C8.28 4.455 8.359 3.91 8.631 3.454C8.903 2.999 9.345 2.67 9.86 2.54L11.8 2.06C12.316 1.93 12.862 2.011 13.318 2.285C13.774 2.559 14.102 3.004 14.23 3.52L14.68 5.32",
);

// Lucide's `snowflake`.
pub const FLAME: (&str, &str) = (
    "flame",
    "v1 24 24;s2 M8.5 14.5C9.881 14.5 11 13.381 11 12C11 10.62 10.5 10 10 9C8.928 6.857 9.776 4.946 12 3C12.5 5.5 14 7.9 16 9.5C18 11.1 19 13 19 15C19 18.866 15.866 22 12 22C8.134 22 5 18.866 5 15C5 13.847 5.433 12.706 6 12C6 13.381 7.119 14.5 8.5 14.5Z",
);

pub const SNOWFLAKE: (&str, &str) = (
    "snowflake",
    "v1 24 24;s2 M10 20L8.75 17.5L6 18M10 4L8.75 6.5L6 6M14 20L15.25 17.5L18 18M14 4L15.25 6.5L18 6M17 21L14 15L10 15M17 3L14 9L15.5 12M2 12L8.5 12L10 9M20 10L18.5 12L20 14M22 12L15.5 12L14 15M4 10L5.5 12L4 14M7 21L10 15L8.5 12M7 3L10 9L14 9",
);

// The weather conditions' icons that are Lucide's own, on the weather icons' 24 x 28 grid: the
// drawings are moved down to the middle of the taller box.

// Lucide's `moon` in its earlier form.
pub const WEATHER_CLEAR_NIGHT: (&str, &str) = (
    "weather-clear-night",
    "v1 24 28;w1.5 M12 5C9.51 7.49 9.51 11.51 12 14C14.49 16.49 18.51 16.49 21 14C21 18.97 16.97 23 12 23C7.03 23 3 18.97 3 14C3 9.03 7.03 5 12 5Z",
);

// Lucide's `triangle-alert`, its arcs as cubics and its dot a filled circle.
pub const WEATHER_EXCEPTIONAL: (&str, &str) = (
    "weather-exceptional",
    "v1 24 28;w1.5 M21.73 20L13.73 6C13.37 5.37 12.71 4.99 11.99 4.99C11.27 4.99 10.61 5.37 10.25 6L2.25 20C1.89 20.62 1.89 21.39 2.25 22.01C2.62 22.63 3.28 23.01 4 23L20 23C20.71 23 21.37 22.62 21.73 22C22.09 21.38 22.09 20.62 21.73 20M12 11L12 15;d1.5 12 19",
);

// Lucide's `sun`, moved 0.01 so its round caps come out the same on every platform's
// trigonometry (they differed by a grey level on Linux). It is drawn 96 px wide with a 6 px line
// and 28 px wide with a 2 px line.
pub const WEATHER_SUNNY: (&str, &str) = (
    "weather-sunny",
    "v1 24 28;w1.5 M16.01 14.01C16.01 16.22 14.22 18.01 12.01 18.01C9.8 18.01 8.01 16.22 8.01 14.01C8.01 11.8 9.8 10.01 12.01 10.01C14.22 10.01 16.01 11.8 16.01 14.01ZM12.01 4.01L12.01 6.01M12.01 22.01L12.01 24.01M4.94 6.94L6.35 8.35M17.67 19.67L19.08 21.08M2.01 14.01L4.01 14.01M20.01 14.01L22.01 14.01M6.35 19.67L4.94 21.08M19.08 6.94L17.67 8.35",
);

// Lucide's `wind`, its arcs as cubics and its numbers rounded.
pub const WEATHER_WINDY: (&str, &str) = (
    "weather-windy",
    "v1 24 28;w1.5 M17.7 9.7C18.5 8.92 19.73 8.78 20.69 9.34C21.66 9.9 22.13 11.04 21.86 12.12C21.58 13.2 20.62 13.97 19.5 14L2 14M9.6 6.6C10.24 5.95 11.23 5.81 12.02 6.27C12.81 6.72 13.2 7.65 12.96 8.53C12.72 9.41 11.91 10.01 11 10L2 10M12.6 21.4C13.24 22.05 14.23 22.19 15.02 21.73C15.81 21.28 16.2 20.35 15.96 19.47C15.72 18.59 14.91 17.99 14 18L2 18",
);
