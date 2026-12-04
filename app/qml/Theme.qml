pragma Singleton
import QtQuick

// Design tokens from DESIGN.md. The canvas is the reMarkable 2's own
// 1872 x 1404 pixels, drawn 1:1. DESIGN.md gives sizes in design pixels (an
// 800 x 600 grid); px() turns one into whole screen pixels (x 2.34).
//
// Drawing 1:1 matters on the tablet: its e-paper renderer resamples images at
// their item size before any scale, so a scaled-up canvas made icons and art
// blocky. Main.qml still scales the canvas to other windows (desktop previews).
QtObject {
    property real pixelScale: 1        // screen pixels per canvas pixel: 1 on the tablet (set by Main.qml)
    property int greyLevels: 0         // the artwork is dithered to these at screen pixels (set by Main.qml)

    // An artwork image through the art provider (ArtImageProvider): decoded at
    // screen pixels, grey, dithered. mode: "crop" (cover the box), "fit", or "width"
    // (as wide as the box, whatever height that gives).
    // retry: a failed download is tried again until it loads (the image stays loading).
    function artSource(url, mode, retry) {
        return url ? "image://art/" + mode + (retry ? "+retry" : "") + "/" + encodeURIComponent(url) : "";
    }

    readonly property real dp: 1872 / 800          // screen pixels per design pixel
    function px(v) { return Math.round(v * dp); }

    readonly property int canvasWidth: 1872
    readonly property int canvasHeight: 1404
    readonly property int pad: px(16)      // all round
    readonly property int columnGutter: px(32)   // between the top row's three columns
    readonly property int cardGutter: px(64)     // between the cards
    readonly property int cardsGap: px(32)       // between the top block and the cards
    readonly property int headerGap: px(32)      // below the weather (82.4 + 32 = 114.4)
    readonly property real cardWidth: Math.floor((canvasWidth - 2 * pad - 3 * cardGutter) / 4)   // 337

    // The only values on screen (artwork aside).
    readonly property color ink: "#000000"
    readonly property color grey: "#555555"     // secondary text
    readonly property color track: "#cccccc"    // bar track
    readonly property color ground: "#ececec"   // behind the artwork
    readonly property color paper: "#ffffff"
    readonly property real stroke: px(1.5)          // thinnest line e-ink holds together

    // Serif for what you read (masthead, summary, art title); sans for what
    // you scan or tap.
    readonly property string serif: "Shippori Mincho B1"
    readonly property string serifTime: "Shippori Mincho B1 ExtraBold"   // its own family: tools/prepare_fonts.py
    readonly property string sans: "Zen Kaku Gothic Antique"

    // Type roles: [size px, CSS line height px]. The headline sizes step by 1.5x
    // from the 16 px text: 16, 24, 36, (54), 81 ~ 80, so each level reads as a
    // clear step from the next (DESIGN.md). 18 (summary) and 14 (labels) sit
    // just off the scale on purpose: reading text and small caps.
    readonly property var h1: [px(80), px(62.4)]       // time, serif 800
    readonly property var h2: [px(36), px(39.6)]       // day, current temperature
    readonly property var h3: [px(24), px(26.4)]       // set point, charge
    readonly property var para: [px(18), px(25.2)]     // summary
    readonly property var caption: [px(18), px(23.4)]  // artwork title
    readonly property var label: [px(14), px(18.2)]    // section labels, sans 500 caps
    readonly property var text: [px(16), px(20.8)]     // everything else

    // Where CSS puts the baseline inside a line box of height `lineBox`: the
    // font's ascent plus half the leading. Both families share the same
    // vertical metrics (hhea ascender 1160, descender 288, per 1000 em).
    function baselineIn(size, lineBox) {
        const ascent = Math.round(1.160 * size);
        const descent = Math.round(0.288 * size);
        return (lineBox - ascent - descent) / 2 + ascent;
    }

    // Cap heights (per em; digits are as tall). The fonts' ascent (1.16 em) sits
    // far above Latin capitals, so the space above them grows with the size:
    // text of different sizes levels its capitals with capTop, not its box tops.
    readonly property real serifCap: 0.737      // Shippori Mincho B1 Bold
    readonly property real timeCap: 0.740       // its ExtraBold, the time
    readonly property real sansCap: 0.700       // Zen Kaku Gothic Antique
    function capTop(size, lineBox, cap) {
        return baselineIn(size, lineBox) - cap * size;
    }
}
