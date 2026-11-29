import QtQuick
import Quickshell.Io
import qs.Commons as Commons
import qs.Ui
import "TrigmarkStatus.js" as Status

BarWidget {
  id: root

  property string countText: ""
  property string countTooltip: ""
  property bool shown: false
  property bool clickable: false

  function apply(view) {
    countText = view.text
    countTooltip = view.visible ? view.tooltip : ""
    shown = view.visible
    clickable = view.clickable
  }

  function refresh() {
    if (!versionProc.running && !statusProc.running)
      versionProc.running = true
  }

  visible: shown
  implicitWidth: shown ? (vertical ? barSize : chip.width) : 0
  implicitHeight: shown ? (vertical ? chip.width : barSize) : 0

  property string themeWarning: ""
  readonly property color chipColor: clickable && themeWarning ? themeWarning : button.activeColor

  FileView {
    id: themeColors
    path: Commons.Color.currentThemePath + "/colors.toml"
    watchChanges: true
    printErrors: false
    onFileChanged: reload()
    onLoaded: root.themeWarning = Status.warningColor(text())
    onLoadFailed: root.themeWarning = ""
  }

  Connections {
    target: Commons.Color
    function onShellValuesChanged() { themeColors.reload() }
  }

  Process {
    id: versionProc
    command: Status.VERSION_COMMAND
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: {
        var check = Status.checkBinary(text)
        if (check.ok)
          statusProc.running = true
        else
          root.apply(check.view)
      }
    }
  }

  Process {
    id: statusProc
    command: Status.STATUS_COMMAND
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: root.apply(Status.fromStatus(text))
    }
  }

  Timer {
    interval: 300000
    running: true
    repeat: true
    triggeredOnStart: true
    onTriggered: root.refresh()
  }

  WidgetButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    text: root.countText
    tooltipText: root.countTooltip
    labelVisible: false
    pressable: root.clickable
    fontSize: 12
    onPressed: function(pressed) {
      if (pressed === Qt.LeftButton && root.clickable && root.bar)
        root.bar.run("omarchy-launch-or-focus-tui --app-id=TUI.float trigmark")
    }
  }

  Rectangle {
    id: chip
    objectName: "chip"
    anchors.centerIn: parent
    width: content.implicitWidth + 20
    height: Math.min(root.barSize, Math.max(20, label.implicitHeight + 4))
    rotation: root.vertical ? -90 : 0
    radius: height / 2
    antialiasing: true
    scale: button.pressScale
    color: Qt.rgba(root.chipColor.r, root.chipColor.g, root.chipColor.b, 0.17)
    border.width: 1
    border.color: root.chipColor

    Row {
      id: content
      anchors.centerIn: parent
      spacing: 6

      Rectangle {
        anchors.verticalCenter: parent.verticalCenter
        objectName: "statusDot"
        width: 6
        height: width
        radius: width / 2
        color: root.chipColor
      }

      Text {
        id: label
        objectName: "countLabel"
        text: root.countText
        textFormat: Text.PlainText
        font.family: "Inter"
        font.pixelSize: button.fontSize
        color: button.foreground
        renderType: Text.NativeRendering
      }
    }
  }
}
