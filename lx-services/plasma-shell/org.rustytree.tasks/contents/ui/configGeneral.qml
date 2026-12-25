// RustyTree Taskbar settings page (2026-12-24): the
// host surface behind host-taskbar-settings. Only
// backed host paint truth: task button labels on/off
// and button width (48-320, default 160 = the width
// main.qml painted before this page existed). cfg_
// aliases bind controls to contents/config/main.xml
// entries; Apply writes Plasmoid.configuration, which
// main.qml reads live. No seat/guest truth here.
// Membrane, established=false, QML unrendered.
import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import org.kde.kcmutils as KCM

KCM.SimpleKCM {
    id: page
    property alias cfg_showLabels: showLabels.checked
    property alias cfg_buttonWidth: buttonWidth.value

    Kirigami.FormLayout {
        QQC2.CheckBox {
            id: showLabels
            Kirigami.FormData.label: i18n("Task buttons:")
            text: i18n("Show labels")
        }
        QQC2.SpinBox {
            id: buttonWidth
            Kirigami.FormData.label: i18n("Button width:")
            from: 48
            to: 320
            stepSize: 8
        }
    }
}
