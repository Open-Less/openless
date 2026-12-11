cmake_minimum_required(VERSION 3.20)
project(openless-qt LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)

find_package(Qt6 REQUIRED COMPONENTS Core Gui Widgets Network Quick WebEngineWidgets)
# Plasma 5 exports the same target name, but its QWindow belongs to Qt 5.
find_package(LayerShellQt 6 QUIET CONFIG)

add_executable(openless-qt src/main.cpp)
target_link_libraries(openless-qt PRIVATE
  Qt6::Core Qt6::Gui Qt6::Widgets Qt6::Network Qt6::Quick Qt6::WebEngineWidgets
)
if(LayerShellQt_FOUND AND LayerShellQt_VERSION VERSION_LESS 7)
  target_link_libraries(openless-qt PRIVATE LayerShellQt::Interface)
  target_compile_definitions(openless-qt PRIVATE OPENLESS_LAYER_SHELL_QT6=1)
else()
  message(STATUS "Qt 6 LayerShellQt unavailable: using ordinary overlay windows")
endif()
install(TARGETS openless-qt RUNTIME DESTINATION lib/openless)
