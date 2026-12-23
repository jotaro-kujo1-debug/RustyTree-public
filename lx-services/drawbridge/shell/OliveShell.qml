// OliveShell.qml — own code. Same QML shell model guest and host.
// Guest: Qt Bridge for C# exposes the C# backend model to this QML.
// Host: native Qt QML (layer-shell-qt under KWin) binds the same model
// shape fed by the .NET/Mono backend over the drawbridge channel.
// Theme tokens identical both sides: Luna Olive bar, green start, black desktop.
import QtQuick
import QtQuick.Controls

Item {
    id: shell
    property var taskbarModel   // rows: id, group, title, side, focused, surface
    property var trayModel      // rows: id, tip
    property string theme: "luna-olive"
    property color barColor: "#5a6b3c"
    property color startColor: "#3c7a2e"
    property color desktopColor: "#000000"

    Rectangle {
        anchors.fill: parent
        color: shell.desktopColor
    }
    Rectangle {
        id: bar
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        height: 30
        color: shell.barColor
        Row {
            anchors.fill: parent
            Button { text: "start"; palette.button: shell.startColor }
            Repeater {
                model: shell.taskbarModel
                Button {
                    text: modelData.title
                    highlighted: modelData.focused
                    onClicked: backend.focusWindow(modelData.id)
                }
            }
            Repeater {
                model: shell.trayModel
                Button {
                    text: modelData.tip
                    onClicked: backend.trayClick(modelData.id)
                }
            }
        }
    }
}
