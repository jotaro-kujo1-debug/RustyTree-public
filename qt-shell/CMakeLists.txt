cmake_minimum_required(VERSION 3.16)
project(qt-shell LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)

find_package(Qt6 REQUIRED COMPONENTS Gui Qml Quick WaylandCompositor)

qt_add_executable(qt-shell main.cpp)
target_link_libraries(qt-shell PRIVATE
    Qt6::Gui
    Qt6::Qml
    Qt6::Quick
    Qt6::WaylandCompositor
)

add_custom_command(TARGET qt-shell POST_BUILD
    COMMAND ${CMAKE_COMMAND} -E copy_if_different
        ${CMAKE_CURRENT_SOURCE_DIR}/main.qml
        $<TARGET_FILE_DIR:qt-shell>/main.qml
    COMMENT "Copying main.qml next to qt-shell")
