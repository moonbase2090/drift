pragma Singleton
import QtQml
QtObject {
    readonly property string currentThemePath: "/test-theme"
    property string palette
    signal shellValuesChanged()
}
