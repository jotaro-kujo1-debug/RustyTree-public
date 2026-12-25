// RustyTree Tasks configure dialog tabs (2026-12-24):
// one Taskbar page, ui/configGeneral.qml. This is the
// real host surface behind the host-taskbar-settings
// token; tasks main.qml opens it via the internal
// configure action. Membrane, established=false.
import QtQuick
import org.kde.plasma.configuration

ConfigModel {
    ConfigCategory {
        name: i18n("Taskbar")
        icon: "configure"
        source: "configGeneral.qml"
    }
}
