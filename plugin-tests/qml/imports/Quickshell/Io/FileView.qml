import QtQml
import qs.Commons as Commons
QtObject {
    property string path
    property bool watchChanges
    property bool printErrors
    signal fileChanged()
    signal loaded()
    signal loadFailed()
    property Connections watcher: Connections {
        target: Commons.Color
        function onPaletteChanged() { if (watchChanges) fileChanged() }
    }
    function reload() {
        if (path === Commons.Color.currentThemePath + "/colors.toml") loaded()
        else loadFailed()
    }
    function text() { return Commons.Color.palette }
}
