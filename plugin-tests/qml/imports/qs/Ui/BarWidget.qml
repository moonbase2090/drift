import QtQuick
Item {
    property QtObject bar
    readonly property bool vertical: bar.vertical
    readonly property int barSize: bar.barSize
}
