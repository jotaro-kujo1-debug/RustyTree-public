// RustyTree tray/clock widget: guest tray paged from seat
// state beside host clock. Membrane, established=false.
import QtQuick
import QtQuick.Layouts
import org.kde.plasma.plasmoid
import org.kde.plasma.components as PlasmaComponents
import org.kde.plasma.plasma5support as Plasma5Support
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
    property string clockText: ""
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
        onTriggered: {
            exec.run("cat " + root.statePath);
            root.clockText = Qt.formatTime(new Date(), "h:mm AP");
        }
    }

    compactRepresentation: RowLayout {
        spacing: 4
        // Paint Seat.trayButtons: seat tray order, session
        // markers excluded; click emits Seat.trayClick so a
        // removed icon refuses stale instead of routing.
        Repeater {
            model: Seat.trayButtons(root.seatState)
            delegate: PlasmaComponents.ToolButton {
                required property var modelData
                text: modelData.title
                onClicked: root.emitClick(Seat.trayClick(
                    root.seatState, modelData.id))
            }
        }
        PlasmaComponents.Label {
            text: root.clockText; color: root.inkText
        }
    }
}
