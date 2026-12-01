cmake_minimum_required(VERSION 3.16)
project(inkdash VERSION 0.1 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

# reMarkable OS 3.29 ships Qt 6.10; keep to APIs available there.
find_package(Qt6 6.5 REQUIRED COMPONENTS Quick Network WebSockets)
if(NOT CMAKE_CROSSCOMPILING)
    find_package(Qt6 6.5 QUIET COMPONENTS QuickTest Test)
endif()
qt_standard_project_setup(REQUIRES 6.5)

set(QML_FILES
    qml/Main.qml
    qml/Dashboard.qml
    qml/Theme.qml
    qml/Fmt.js
    qml/Power.js
    qml/Swipe.js
    qml/SwipeLayer.qml
    qml/SwipeZone.qml
    qml/LowBattery.qml
    qml/BatteryMark.qml
    qml/Txt.qml
    qml/SectionLabel.qml
    qml/Icon.qml
    qml/CircleButton.qml
    qml/TextButton.qml
    qml/Masthead.qml
    qml/Weather.qml
    qml/EventList.qml
    qml/TodoList.qml
    qml/Artwork.qml
    qml/ActivityPanel.qml
    qml/IconButton.qml
    qml/TimerRow.qml
    qml/MediaRow.qml
    qml/MediaHero.qml
    qml/CardSlot.qml
    qml/HeatCard.qml
    qml/ActionsCard.qml
    qml/CarCard.qml
    qml/HomeCard.qml
    qml/Gallery.qml
    qml/TouchTest.qml
    qml/RefreshPolicy.qml
    qml/Pager.qml
    qml/RecipeCard.qml
    qml/RecipePicker.qml
    qml/CookingView.qml
    qml/CookingNav.qml
    qml/Week.js
    qml/WeekView.qml
    qml/ContentsPage.qml
    qml/Pages.qml
)
# Serve qml/Foo.qml as qrc:/qt/qml/inkdash/Foo.qml so the module stays flat.
foreach(f IN LISTS QML_FILES)
    get_filename_component(alias "${f}" NAME)
    set_source_files_properties("${f}" PROPERTIES QT_RESOURCE_ALIAS "${alias}")
endforeach()
set_source_files_properties(qml/Theme.qml PROPERTIES QT_QML_SINGLETON_TYPE TRUE)

qt_add_qml_module(inkdash_ui
    STATIC
    URI inkdash
    VERSION 1.0
    # Keep the module's build dir from colliding with the 'inkdash' executable.
    OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/qml/inkdash"
    QML_FILES ${QML_FILES}
    SOURCES src/datasource.h src/datasource.cpp src/inputactivity.h src/inputactivity.cpp
            src/battery.h src/battery.cpp
            src/artnetwork.h src/artnetwork.cpp src/artimage.h src/artimage.cpp src/fonts.h src/fonts.cpp
            src/timezones.h src/timezones.cpp
)

# Icons, fonts, artwork and the fake data snapshot, compiled in.
set(REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/..")
file(GLOB ICON_FILES CONFIGURE_DEPENDS "${REPO_ROOT}/assets/icons/*.svg")
file(GLOB FONT_FILES CONFIGURE_DEPENDS "${REPO_ROOT}/assets/fonts/*.ttf")
file(GLOB ART_FILES CONFIGURE_DEPENDS "${REPO_ROOT}/assets/art/*.png" "${REPO_ROOT}/assets/art/catalog.json")
qt_add_resources(inkdash_ui "assets"
    PREFIX "/"
    BASE "${REPO_ROOT}/assets"
    FILES ${ICON_FILES} ${FONT_FILES} ${ART_FILES}
)
qt_add_resources(inkdash_ui "data"
    PREFIX "/"
    BASE "${REPO_ROOT}"
    FILES "${REPO_ROOT}/data/fake-data.json"
)

# The generated QML type registrations include datasource.h by bare name.
target_include_directories(inkdash_ui PUBLIC src)
target_link_libraries(inkdash_ui PUBLIC Qt6::Quick Qt6::Network Qt6::WebSockets)

qt_add_executable(inkdash src/main.cpp)
target_link_libraries(inkdash PRIVATE inkdash_uiplugin Qt6::Quick Qt6::Network Qt6::WebSockets)

install(TARGETS inkdash RUNTIME DESTINATION bin)

if(TARGET Qt6::QuickTest AND NOT CMAKE_CROSSCOMPILING)
    enable_testing()
    qt_add_executable(tst_qml tests/tst_qml.cpp)
    target_link_libraries(tst_qml PRIVATE Qt6::QuickTest inkdash_uiplugin)
    target_include_directories(tst_qml PRIVATE src)
    add_test(NAME qml COMMAND tst_qml -input ${CMAKE_CURRENT_SOURCE_DIR}/tests)
    set_tests_properties(qml PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")
endif()

if(TARGET Qt6::Test AND NOT CMAKE_CROSSCOMPILING)
    enable_testing()
    qt_add_executable(tst_datasource tests/tst_datasource.cpp)
    target_link_libraries(tst_datasource PRIVATE Qt6::Test Qt6::WebSockets inkdash_ui inkdash_uiplugin)
    add_test(NAME datasource COMMAND tst_datasource)
    set_tests_properties(datasource PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")
endif()

if(TARGET Qt6::Test AND NOT CMAKE_CROSSCOMPILING)
    qt_add_executable(tst_inputactivity tests/tst_inputactivity.cpp)
    target_link_libraries(tst_inputactivity PRIVATE Qt6::Test inkdash_ui inkdash_uiplugin)
    add_test(NAME inputactivity COMMAND tst_inputactivity)
    set_tests_properties(inputactivity PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")

    qt_add_executable(tst_battery tests/tst_battery.cpp)
    target_link_libraries(tst_battery PRIVATE Qt6::Test inkdash_ui inkdash_uiplugin)
    add_test(NAME battery COMMAND tst_battery)
    set_tests_properties(battery PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")

    qt_add_executable(tst_artnetwork tests/tst_artnetwork.cpp)
    target_link_libraries(tst_artnetwork PRIVATE Qt6::Test Qt6::Network inkdash_ui inkdash_uiplugin)
    add_test(NAME artnetwork COMMAND tst_artnetwork)
    set_tests_properties(artnetwork PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")

    qt_add_executable(tst_artimage tests/tst_artimage.cpp)
    target_link_libraries(tst_artimage PRIVATE Qt6::Test Qt6::Quick inkdash_ui inkdash_uiplugin)
    add_test(NAME artimage COMMAND tst_artimage)
    set_tests_properties(artimage PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")
endif()
