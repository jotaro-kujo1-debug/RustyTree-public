// qt-shell — entry point. Loads main.qml from the binary's directory.
#include <QCoreApplication>
#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QDebug>

int main(int argc, char *argv[])
{
    QGuiApplication app(argc, argv);
    app.setApplicationName("qt-shell");
    QQmlApplicationEngine engine;
    const QString qml = QCoreApplication::applicationDirPath() + QStringLiteral("/main.qml");
    engine.load(QUrl::fromLocalFile(qml));
    if (engine.rootObjects().isEmpty()) {
        qCritical() << "qt-shell: failed to load" << qml;
        return 1;
    }
    qInfo() << "qt-shell: compositor up, socket rustytree-0";
    return app.exec();
}
