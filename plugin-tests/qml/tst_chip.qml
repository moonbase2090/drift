import QtQuick
import QtTest
import qs.Commons as Commons
import "io.github.moonbase2090.trigmark" as Plugin
import "io.github.moonbase2090.trigmark/TrigmarkStatus.js" as Status

Item {
    width: 300
    height: 200
    QtObject {
        id: barHost
        property bool vertical: false
        property int barSize: 26
        property var launched: []
        function run(command) { launched.push(command) }
    }
    Plugin.BarWidget { id: widget; bar: barHost }
    TestCase {
        name: "SyncedBarChip"
        when: windowShown
        function init() {
            barHost.vertical = false
            barHost.launched = []
            widget.apply(Status.fromStatus('{"text":"3"}\nexit:1'))
        }
        function test_click() {
            verify(widget.visible)
            mouseClick(widget, widget.width / 2, widget.height / 2, Qt.RightButton)
            compare(barHost.launched.length, 0)
            mouseClick(widget, widget.width / 2, widget.height / 2, Qt.LeftButton)
            compare(barHost.launched, ["omarchy-launch-or-focus-tui --app-id=TUI.float trigmark"])
        }
        function test_label_and_rotation() {
            const label = findChild(widget, "countLabel")
            const chip = findChild(widget, "chip")
            compare(label.text, "3 drifted")
            compare(label.font.family, "Inter")
            compare(label.font.pixelSize, 12)
            compare(chip.rotation, 0)
            tryVerify(() => widget.width > barHost.barSize)
            const width = widget.width
            barHost.vertical = true
            compare(chip.rotation, -90)
            compare(widget.width, barHost.barSize)
            compare(widget.height, width)
        }
        function test_live_palette() {
            const chip = findChild(widget, "chip")
            const dot = findChild(widget, "statusDot")
            verify(chip.border.width > 0)
            for (const color of ["#e0af68", "#44aa99"]) {
                Commons.Color.palette = 'yellow = "' + color + '"'
                tryCompare(chip.border, "color", color)
                compare(dot.color, color)
            }
        }
        function test_clean_collapses() {
            verify(widget.visible)
            widget.apply(Status.fromStatus('{"text":""}\nexit:0'))
            compare(widget.visible, false)
            compare(widget.width, 0)
            compare(widget.height, 0)
        }
    }
}
