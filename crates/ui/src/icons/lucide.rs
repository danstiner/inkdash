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

// Lucide's `chef-hat`, its arcs as cubics.
pub const CHEF_HAT: (&str, &str) = (
    "chef-hat",
    "v1 24 24;s2 M17 21C17.552 21 18 20.552 18 20L18 14.65C18 14.193 18.316 13.806 18.727 13.609C20.484 12.771 21.382 10.79 20.855 8.916C20.329 7.042 18.529 5.82 16.593 6.02C15.804 4.185 13.998 2.996 12 2.996C10.002 2.996 8.196 4.185 7.407 6.02C5.472 5.821 3.674 7.043 3.147 8.916C2.621 10.789 3.518 12.769 5.273 13.608C5.684 13.806 6 14.193 6 14.649L6 20C6 20.552 6.448 21 7 21ZM6 17L18 17",
);

// Lucide's `timer`, its circle as cubics.
pub const TIMER: (&str, &str) = (
    "timer",
    "v1 24 24;s2 M10 2L14 2M12 14L15 11M12 6C7.582 6 4 9.582 4 14C4 18.418 7.582 22 12 22C16.418 22 20 18.418 20 14C20 9.582 16.418 6 12 6",
);

// Lucide's `play`.
pub const PLAY: (&str, &str) = ("play", "v1 24 24;s2 M6 3L20 12L6 21Z");

// Lucide's `pause`, its two bars' corners as cubics.
pub const PAUSE: (&str, &str) = (
    "pause",
    "v1 24 24;s2 M15 4L17 4C17.552 4 18 4.448 18 5L18 19C18 19.552 17.552 20 17 20L15 20C14.448 20 14 19.552 14 19L14 5C14 4.448 14.448 4 15 4ZM7 4L9 4C9.552 4 10 4.448 10 5L10 19C10 19.552 9.552 20 9 20L7 20C6.448 20 6 19.552 6 19L6 5C6 4.448 6.448 4 7 4Z",
);

// Lucide's `bell-ring`, its arcs as cubics.
pub const BELL_RING: (&str, &str) = (
    "bell-ring",
    "v1 24 24;s2 M10.268 21C10.625 21.619 11.286 22 12 22C12.714 22 13.375 21.619 13.732 21M22 8C22 5.7 21.2 3.7 20 2M3.262 15.326C2.995 15.619 2.926 16.041 3.086 16.403C3.245 16.766 3.604 17 4 17L20 17C20.396 17 20.756 16.767 20.916 16.404C21.076 16.042 21.007 15.619 20.74 15.326C19.41 13.956 18 12.499 18 8C18 4.686 15.314 2 12 2C8.686 2 6 4.686 6 8C6 12.499 4.589 13.956 3.262 15.326M4 2C2.8 3.7 2 5.7 2 8",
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
