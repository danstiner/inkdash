import QtQuick
import QtTest
import inkdash

Item {
    id: root
    width: 800; height: 600

    Component { id: shotC; ScreenImage { width: 18; height: 18; source: "qrc:/icons/bulb.svg" } }
    Component { id: iconC; Icon { name: "bulb"; size: 30 } }

    TestCase {
        name: "ScreenImage"
        when: windowShown

        property real saved: 1
        function init() { saved = Theme.pixelScale; Theme.pixelScale = 2.34 }
        function cleanup() { Theme.pixelScale = saved }

        // The image item is screen-sized and scaled back, so the reMarkable's
        // e-paper renderer, which resamples images at their item size, works
        // at the screen's resolution.
        function test_inner_image_is_screen_sized() {
            const s = createTemporaryObject(shotC, root)
            const img = findChild(s, "image")
            compare(img.width, Math.round(18 * 2.34))
            compare(img.height, Math.round(18 * 2.34))
            fuzzyCompare(img.scale, 1 / 2.34, 1e-9)
            compare(img.transformOrigin, Item.TopLeft)
            compare(img.sourceSize.width, img.width)
            compare(img.sourceSize.height, img.height)
            fuzzyCompare(img.width * img.scale, 18, 0.25)     // still 18 canvas px on screen
        }

        function test_follows_the_scale() {
            const s = createTemporaryObject(shotC, root)
            Theme.pixelScale = 1
            compare(findChild(s, "image").width, 18)
        }

        function test_painted_size_in_canvas_pixels() {
            const s = createTemporaryObject(shotC, root, { fillMode: Image.PreserveAspectFit })
            tryCompare(s, "status", Image.Ready)
            fuzzyCompare(s.paintedWidth, 18, 0.5)
            fuzzyCompare(s.paintedHeight, 18, 0.5)
        }

        function test_icon_uses_it() {
            const icon = createTemporaryObject(iconC, root)
            compare(icon.width, 30)
            compare(findChild(icon, "image").width, Math.round(30 * 2.34))
        }
    }
}
