pragma Singleton
import QtQuick

// Design tokens from DESIGN.md. Sizes are pixels of the 800 x 600 canvas,
// scaled to the reMarkable 2's 1872 x 1404 (1 px ~ 0.26 mm) by Main.qml.
QtObject {
    property real pixelScale: 1        // screen pixels per canvas pixel (set by Main.qml)
    property int greyLevels: 0         // the artwork is dithered to these at screen pixels (set by Main.qml)

    // An artwork image through the art provider (ArtImageProvider): decoded at
    // screen pixels, grey, dithered. mode: "crop" (cover the box) or "fit".
    function artSource(url, mode) {
        return url ? "image://art/" + mode + "/" + encodeURIComponent(url) : "";
    }

    readonly property int canvasWidth: 800
    readonly property int canvasHeight: 600
    readonly property int pad: 16      // all round
    readonly property int columnGutter: 32   // between the top row's three columns
    readonly property int cardGutter: 64     // between the cards
    readonly property int cardsGap: 48       // between the top block and the cards
    readonly property int headerGap: 34      // below the weather (82.4 + 34 = 116.4)
    readonly property real cardWidth: (canvasWidth - 2 * pad - 3 * cardGutter) / 4   // 144

    // The only values on screen (artwork aside).
    readonly property color ink: "#000000"
    readonly property color grey: "#555555"     // secondary text
    readonly property color track: "#cccccc"    // bar track
    readonly property color ground: "#ececec"   // behind the artwork
    readonly property color paper: "#ffffff"
    readonly property real stroke: 1.5          // thinnest line e-ink holds together

    // Serif for what you read (masthead, summary, art title); sans for what
    // you scan or tap.
    readonly property string serif: "Shippori Mincho B1"
    readonly property string serifTime: "Shippori Mincho B1 ExtraBold"   // its own family: tools/prepare_fonts.py
    readonly property string sans: "Zen Kaku Gothic Antique"

    // Type roles: [size px, CSS line height px].
    readonly property var h1: [80, 62.4]       // time, serif 800
    readonly property var h2: [28, 30.8]       // day, temperatures, set point, charge
    readonly property var para: [18, 25.2]     // summary
    readonly property var caption: [18, 23.4]  // artwork title
    readonly property var label: [14, 18.2]    // section labels, sans 500 caps
    readonly property var text: [16, 20.8]     // everything else

    // Where CSS puts the baseline inside a line box of height `lineBox`: the
    // font's ascent plus half the leading. Both families share the same
    // vertical metrics (hhea ascender 1160, descender 288, per 1000 em).
    function baselineIn(size, lineBox) {
        const ascent = Math.round(1.160 * size);
        const descent = Math.round(0.288 * size);
        return (lineBox - ascent - descent) / 2 + ascent;
    }
}
