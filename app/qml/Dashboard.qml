import QtQuick

// The dashboard on its 800 x 480 canvas (DESIGN.md, "Layout"). Coordinates
// follow the browser render of the design reference, dashboard.html:
//
//   28 px padding, 24 px gutters
//   top:    [time, date, weather] [today]  [artwork]      three 232 px columns
//           [summary, under the first two columns]  [caption]
//   bottom: [heat] [lights] [car] [home]                  four 168 px columns,
//                                                         bottom-aligned
Item {
    id: dash
    required property var d
    required property date now
    required property var art
    required property url artBase
    signal menuRequested()
    signal artTapped()

    width: Theme.canvasWidth
    height: Theme.canvasHeight

    readonly property real col3: (width - 2 * Theme.pad - 2 * Theme.gutter) / 3     // 232
    readonly property real col4: (width - 2 * Theme.pad - 3 * Theme.gutter) / 4     // 168
    readonly property real cardsTop: height - Theme.pad - 95                        // 357
    readonly property real topBottom: cardsTop - 13.6                               // end of summary and caption

    Masthead {
        x: Theme.pad
        y: Theme.pad
        now: dash.now
        weather: dash.d.weather
        onMenuRequested: dash.menuRequested()
    }

    TodayList {
        x: Theme.pad + dash.col3 + Theme.gutter
        y: Theme.pad
        width: dash.col3
        height: summary.y - 18 - y
        now: dash.now
        events: dash.d.calendar ? dash.d.calendar.today : []
        tasks: dash.d.tasks || []
    }

    // One or two lines of LLM-written summary, sitting on the caption's last line.
    Txt {
        id: summary
        x: Theme.pad
        width: 2 * dash.col3 + Theme.gutter
        boxTop: dash.topBottom - Math.max(1, lineCount) * Theme.para[1]
        wrapMode: Text.Wrap
        maximumLineCount: 2
        elide: Text.ElideRight
        text: dash.d.summary || ""
        font.family: Theme.serif
        font.weight: Font.Medium
        font.pixelSize: Theme.para[0]
        lineBox: Theme.para[1]
    }

    Artwork {
        x: Theme.pad + 2 * (dash.col3 + Theme.gutter)
        y: Theme.pad
        width: dash.col3
        height: dash.topBottom - y
        art: dash.art
        base: dash.artBase
        onTapped: dash.artTapped()
    }

    HeatCard {
        x: Theme.pad
        y: dash.cardsTop
        climate: dash.d.climate
    }
    LightsCard {
        x: Theme.pad + dash.col4 + Theme.gutter
        y: dash.cardsTop
        lights: dash.d.lights || []
    }
    CarCard {
        x: Theme.pad + 2 * (dash.col4 + Theme.gutter)
        y: dash.cardsTop
        car: dash.d.car
    }
    HomeCard {
        x: Theme.pad + 3 * (dash.col4 + Theme.gutter)
        y: dash.cardsTop
        home: dash.d.home
    }
}
