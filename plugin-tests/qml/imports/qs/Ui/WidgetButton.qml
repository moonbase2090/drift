import QtQuick
Item {
    id: button
    property QtObject bar
    property string text
    property string tooltipText
    property bool labelVisible
    property bool pressable
    property real fontSize
    property real pressScale: 1
    property color activeColor: "red"
    property color foreground: "white"
    signal pressed(int button)
    MouseArea {
        anchors.fill: parent
        enabled: button.pressable
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        onPressed: mouse => button.pressed(mouse.button)
    }
}
