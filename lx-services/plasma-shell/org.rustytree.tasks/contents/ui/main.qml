// RustyTree task list widget: replaces KDE task manager.
// Merged Linux + guest buttons paged from seat state; click
// routes linux:* kwin-raise, hwnd:* guest-focus. Membrane,
// established=false, no PC proof.
import QtQuick
import QtQuick.Layouts
import org.kde.plasma.plasmoid
import org.kde.plasma.components as PlasmaComponents
import org.kde.plasma.plasma5support as Plasma5Support
import org.kde.kirigami as Kirigami
import "../code/seat.js" as Seat

PlasmoidItem {
    id: root
    readonly property color oliveBar: "#7a8b4f"
    readonly property color oliveDark: "#4c5a2e"
    readonly property color oliveLight: "#a8b97f"
    readonly property color startGreen: "#5e7c3a"
    readonly property color inkText: "#101408"
    property string statePath: "~/.local/share/rustytree/shell-state.txt"
    property string clickSink: "rustytree-shell-click"
    property var seatState: ({windows: [], tray: [], guestAwake: false})
    preferredRepresentation: compactRepresentation
    function emitClick(record) {
        exec.run(root.clickSink + " '" + record + "' 2>/dev/null || " +
            "{ mkdir -p ~/.local/share/rustytree; " +
            "printf '%s\\n' '" + record + "' >> " +
            "~/.local/share/rustytree/clicks.log; }");
    }

    Plasma5Support.DataSource {
        id: exec
        engine: "executable"
        connectedSources: []
        onNewData: function(source, data) {
            if (source.indexOf("cat ") === 0)
                root.seatState = Seat.parseState(data["stdout"] || "");
            disconnectSource(source);
        }
        function run(cmd) { connectSource(cmd); }
    }
    Timer {
        interval: 1000; running: true; repeat: true; triggeredOnStart: true
        onTriggered: exec.run("cat " + root.statePath)
    }

    compactRepresentation: RowLayout {
        spacing: 2
        Repeater {
            model: Seat.taskButtons(root.seatState)
            delegate: Rectangle {
                required property var modelData
                implicitWidth: 160; implicitHeight: 36; radius: 3
                color: modelData.pressed ? root.oliveDark : root.oliveBar
                border.color: root.oliveDark
                Kirigami.Icon {
                    anchors.left: parent.left; anchors.leftMargin: 6
                    anchors.verticalCenter: parent.verticalCenter
                    width: 24; height: 24
                    source: modelData.icon && modelData.icon !== "-"
                        ? modelData.icon : "window"
                }
                PlasmaComponents.Label {
                    anchors.fill: parent; anchors.margins: 6
                    anchors.leftMargin: 36
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    text: modelData.title
                    color: modelData.pressed ? "white" : root.inkText
                }
                MouseArea {
                    anchors.fill: parent
                    onClicked: root.emitClick(
                        Seat.clickRoute(root.seatState, modelData.id))
                }
            }
        }
    }
}
