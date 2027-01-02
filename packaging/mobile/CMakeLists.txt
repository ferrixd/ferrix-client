# Puts the library that Rust has made into an app for Android or iOS. Called by
# `cargo xtask package android` and `ios`, which say where the libraries are:
#
# FERRIX_LIBS     a directory with one for each architecture
# FERRIX_ANDROID  the sources for Java, with the licenses
# FERRIX_VERSION  such as 1.2.3
cmake_minimum_required(VERSION 3.22)
project(ferrix VERSION ${FERRIX_VERSION} LANGUAGES CXX)

if(NOT DEFINED FERRIX_LIBS)
    message(FATAL_ERROR "FERRIX_LIBS is missing: use `cargo xtask package`")
endif()
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

find_package(Qt6 REQUIRED COMPONENTS Core Gui Network Qml Quick QuickControls2 Multimedia)
qt_policy(SET QTP0002 NEW)
qt_standard_project_setup()

set(ui ${CMAKE_CURRENT_SOURCE_DIR}/../../crates/ferrix-app/ui)

if(ANDROID)
    # Leaves out what Ferrix does not use. The app would be a third larger.
    find_program(scanner qmlimportscanner REQUIRED NO_DEFAULT_PATH
        PATHS ${QT_HOST_PATH}/${QT6_HOST_INFO_LIBEXECDIR} ${QT_HOST_PATH}/${QT6_HOST_INFO_BINDIR})
    configure_file(imports.sh ${CMAKE_CURRENT_BINARY_DIR}/imports.sh @ONLY)
    foreach(kind "" _RELEASE _RELWITHDEBINFO _DEBUG)
        set_property(TARGET Qt6::qmlimportscanner PROPERTY
            IMPORTED_LOCATION${kind} ${CMAKE_CURRENT_BINARY_DIR}/imports.sh)
    endforeach()
endif()

qt_add_executable(ferrix MANUAL_FINALIZATION main.cpp)
target_link_libraries(ferrix PRIVATE
    Qt6::Core Qt6::Gui Qt6::Network Qt6::Qml Qt6::Quick Qt6::QuickControls2 Qt6::Multimedia)

if(ANDROID)
    set(libs ${FERRIX_LIBS}/${ANDROID_ABI})
    target_link_libraries(ferrix PRIVATE ${libs}/libferrix_app.a ${libs}/libvpx.a log android aaudio mediandk OpenSLES)
    target_link_options(ferrix PRIVATE
        -Wl,--version-script=${CMAKE_CURRENT_SOURCE_DIR}/exports.map -Wl,--gc-sections -Wl,--icf=safe)
    # The numbers of versions have to grow.
    math(EXPR code "${PROJECT_VERSION_MAJOR} * 1000000 + ${PROJECT_VERSION_MINOR} * 1000 + ${PROJECT_VERSION_PATCH}")
    set_target_properties(ferrix PROPERTIES
        QT_ANDROID_PACKAGE_SOURCE_DIR ${FERRIX_ANDROID}
        QT_ANDROID_PACKAGE_NAME chat.ferrix.app
        QT_ANDROID_MIN_SDK_VERSION 29
        QT_ANDROID_TARGET_SDK_VERSION 35
        # The libraries of Google want it, and it changes nothing for users.
        QT_ANDROID_COMPILE_SDK_VERSION 36
        QT_ANDROID_VERSION_CODE ${code}
        QT_ANDROID_VERSION_NAME ${FERRIX_VERSION}
        # Reads pushes while the rest is not there.
        QT_ANDROID_EXTRA_LIBS ${libs}/libferrix_push.so
        # Small to download. Android unpacks the libraries when it installs.
        QT_ANDROID_LEGACY_PACKAGING TRUE
        # The interface is inside of the library, where the tools of Qt do not
        # look for what it imports.
        QT_QML_ROOT_PATH ${ui})
    # The system plays videos itself, and nobody debugs an interface here.
    qt_import_plugins(ferrix EXCLUDE Qt6::QFFmpegMediaPlugin EXCLUDE_BY_TYPE qmltooling)
elseif(IOS)
    set(pictures ${CMAKE_CURRENT_SOURCE_DIR}/ios/Assets.xcassets)
    target_sources(ferrix PRIVATE ${pictures})
    set_source_files_properties(${pictures} PROPERTIES MACOSX_PACKAGE_LOCATION Resources)
    target_link_libraries(ferrix PRIVATE ${FERRIX_LIBS}/libferrix_app.a ${FERRIX_LIBS}/libvpx.a
        "-framework AVFoundation" "-framework AudioToolbox" "-framework CoreAudio" "-framework Security"
        "-framework SystemConfiguration")
    set_target_properties(ferrix PROPERTIES
        MACOSX_BUNDLE TRUE
        MACOSX_BUNDLE_INFO_PLIST ${CMAKE_CURRENT_SOURCE_DIR}/ios/Info.plist
        XCODE_ATTRIBUTE_PRODUCT_BUNDLE_IDENTIFIER chat.ferrix.Ferrix
        XCODE_ATTRIBUTE_TARGETED_DEVICE_FAMILY "1,2"
        XCODE_ATTRIBUTE_ASSETCATALOG_COMPILER_APPICON_NAME AppIcon
        XCODE_ATTRIBUTE_MARKETING_VERSION ${FERRIX_VERSION}
        XCODE_ATTRIBUTE_CURRENT_PROJECT_VERSION ${FERRIX_VERSION}
        # Qt is a part of the program, and this is where it sees which parts.
        QT_QML_IMPORT_SCANNER_EXTRA_ROOT_PATHS ${ui})
    qt_import_qml_plugins(ferrix)
    # The system plays videos itself, and FFmpeg would be twenty megabytes more.
    qt_import_plugins(ferrix EXCLUDE Qt6::QFFmpegMediaPlugin)
endif()

qt_finalize_executable(ferrix)
