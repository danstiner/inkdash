import QtQuick
import QtTest
import inkdash
import "../qml/Fmt.js" as Fmt

// The artwork of the day keeps the work on screen until the next one's picture has
// loaded: a load that fails (the provider retries it) changes nothing on screen.
Item {
    id: root
    width: 1872; height: 1404

    readonly property var a: ({ id: "a", rev: "1", title: "Wheat Field", artist: "Vincent van Gogh", date: "1889" })
    readonly property var b: ({ id: "b", title: "The Great Wave", artist: "Katsushika Hokusai", date: "1831" })
    readonly property var gone: ({ id: "nonexistent", title: "Never Arrives", artist: "Nobody", date: "1900" })

    Component {
        id: artC
        Artwork {
            width: Theme.px(234.7); height: Theme.px(342.3)
            base: "http://stub/art/"
            art: undefined
        }
    }
    SignalSpy { id: sourceSpy; signalName: "sourceChanged" }
    SignalSpy { id: statusSpy; signalName: "statusChanged" }
    SignalSpy { id: titleSpy; signalName: "textChanged" }

    TestCase {
        name: "ArtOfDay"

        function test_schedule_names_each_day() {
            const items = [{ id: "a" }, { id: "b" }, { id: "c" }, { id: "d" }, { id: "e" }]
            const s = { start: "2026-12-04", ids: ["c", "a", "nope"] }
            compare(Fmt.artOfDay(items, s, new Date(2026, 11, 4, 0, 0)), 2)     // day 0, from midnight
            compare(Fmt.artOfDay(items, s, new Date(2026, 11, 4, 23, 59)), 2)
            compare(Fmt.artOfDay(items, s, new Date(2026, 11, 5, 0, 0)), 0)     // day 1
            // Not covered (an id the catalog lacks, past the end, before the start, no schedule):
            // a random work from the date, the same all day, with nothing remembered.
            const day = new Date(2026, 11, 6, 9, 0)
            const k = Fmt.artOfDay(items, s, day)
            verify(k >= 0 && k < 5)
            compare(Fmt.artOfDay(items, s, new Date(2026, 11, 6, 23, 59)), k)
            compare(Fmt.artOfDay(items, undefined, day), k)
            compare(Fmt.artOfDay(items, { start: "2026-12-04", ids: [] }, day), k)
            compare(Fmt.artOfDay([], s, day), -1)
            // Over a year of uncovered days the works come up about evenly, and neighbours differ.
            const big = []; for (let i = 0; i < 100; i++) big.push({ id: "w" + i })
            const seen = {}; let repeats = 0, last = -1
            for (let n = 0; n < 365; n++) {
                const i = Fmt.artOfDay(big, undefined, new Date(2027, 0, 1 + n, 12, 0))
                seen[i] = (seen[i] || 0) + 1
                if (i === last) repeats++
                last = i
            }
            verify(Object.keys(seen).length > 90, "works seen: " + Object.keys(seen).length)
            verify(Math.max(...Object.values(seen)) <= 10)
            verify(repeats <= 8, "same work two days running: " + repeats)
            // A year on, across both clock changes, the days still count whole.
            const long = { start: "2026-12-04", ids: new Array(400).fill("a") }
            long.ids[365] = "e"
            compare(Fmt.artOfDay(items, long, new Date(2027, 11, 4, 0, 30)), 4)
        }
    }

    TestCase {
        name: "Artwork"
        when: windowShown

        function find(item, name) {
            if (item.objectName === name) return item;
            for (let i = 0; i < item.children.length; ++i) {
                const f = find(item.children[i], name);
                if (f) return f;
            }
            return null;
        }
        function make(art) {
            return createTemporaryObject(artC, root, { art: art });
        }
        function picture(fig) { return find(fig, "artImage"); }
        function title(fig) { return find(fig, "artTitle").text; }
        function spyOn(fig) {
            sourceSpy.target = picture(fig); sourceSpy.clear();
            statusSpy.target = picture(fig); statusSpy.clear();
            titleSpy.target = find(fig, "artTitle"); titleSpy.clear();
        }

        function test_the_work_shows_once_loaded() {
            const fig = make(root.a);
            compare(picture(fig).source.toString(),
                    Theme.artSource("http://stub/art/a-panel.png?v=1", "width", true));
            compare(picture(fig).status, Image.Ready);
            compare(title(fig), "Wheat Field");
        }

        // The picture starts at the top, as wide as the column; the caption follows it.
        function test_a_wide_work_sits_at_the_top_with_its_caption_under_it() {
            const fig = make({ id: "wide", title: "Wide", artist: "A", date: "1" })
            const box = find(fig, "artBox"), pic = picture(fig), t = find(fig, "artTitle")
            compare(pic.status, Image.Ready)
            compare(box.y, 0)
            compare(box.height, Math.round(fig.width / 2))
            compare(pic.y, 0)
            compare(pic.height, box.height)
            const capY = t.mapToItem(fig, 0, t.baselineOffset).y - Theme.serifCap * t.font.pixelSize
            verify(Math.abs(capY - (box.height + Theme.px(12))) < 1.5)
            verify(fig.creditTop + Theme.text[1] < fig.height - Theme.px(100))      // the spare room is below
        }
        function test_a_tall_work_fills_the_room_above_a_bottom_caption() {
            const fig = make({ id: "tall", title: "Tall", artist: "A", date: "1" })
            const box = find(fig, "artBox"), pic = picture(fig)
            compare(box.height, fig.maxBox)
            compare(fig.creditTop + Theme.text[1], fig.height)
            compare(pic.height, 2 * fig.width)                                       // cut evenly, top and bottom
            compare(pic.y, Math.round((box.height - pic.height) / 2))
            verify(box.clip)
        }
        function test_no_picture_yet_keeps_the_caption_at_the_bottom() {
            const fig = make(root.gone)
            compare(find(fig, "artBox").height, fig.maxBox)
            compare(fig.creditTop + Theme.text[1], fig.height)
        }

        function test_the_picture_is_retried_by_the_provider() {
            verify(picture(make(root.a)).source.toString().startsWith("image://art/width+retry/"));
        }

        function test_a_new_work_replaces_the_old_one_once_loaded() {
            const fig = make(root.a);
            fig.art = root.b;
            compare(picture(fig).source.toString(), Theme.artSource("http://stub/art/b-panel.png", "width", true));
            compare(title(fig), "The Great Wave");
        }

        function test_a_failed_load_keeps_the_work_on_screen() {
            const fig = make(root.a);
            const before = picture(fig).source;
            spyOn(fig);
            ignoreWarning(/Failed to get image from provider/);
            fig.art = root.gone;
            compare(picture(fig).source, before);
            compare(picture(fig).status, Image.Ready);
            compare(title(fig), "Wheat Field");                  // the caption goes with the picture
            // Nothing on screen changed, so nothing is redrawn.
            compare(sourceSpy.count, 0);
            compare(statusSpy.count, 0);
            compare(titleSpy.count, 0);
        }

        function test_a_later_work_still_replaces_it() {
            const fig = make(root.a);
            ignoreWarning(/Failed to get image from provider/);
            fig.art = root.gone;
            fig.art = root.b;
            compare(picture(fig).source.toString(), Theme.artSource("http://stub/art/b-panel.png", "width", true));
            compare(title(fig), "The Great Wave");
        }

        function test_a_failed_load_keeps_the_picture_when_the_base_moves_too() {
            // The built-in artwork is showing when the add-on's catalog arrives.
            const fig = createTemporaryObject(artC, root, { art: root.a, base: "qrc:/art/" });
            const before = picture(fig).source;
            ignoreWarning(/Failed to get image from provider/);
            ignoreWarning(/Failed to get image from provider/);
            fig.art = root.gone;
            fig.base = "http://stub/art/";
            compare(picture(fig).source, before);
            compare(title(fig), "Wheat Field");
        }

        function test_a_first_failure_shows_the_caption_alone() {
            const fig = make(undefined);
            ignoreWarning(/Failed to get image from provider/);
            fig.art = root.gone;
            compare(picture(fig).source.toString(), "");
            compare(title(fig), "Never Arrives");
        }

        function test_new_details_for_the_work_on_screen_show_at_once() {
            const fig = make(root.a);
            fig.art = Object.assign({}, root.a, { title: "Wheat Field with Cypresses" });   // the catalog refreshed
            compare(title(fig), "Wheat Field with Cypresses");
        }

        function test_no_work_shows_nothing() {
            const fig = make(root.a);
            fig.art = undefined;
            compare(picture(fig).source.toString(), "");
            compare(title(fig), "");
        }
    }
}
