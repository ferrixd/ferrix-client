import QtQuick
import QtQuick.Shapes
import "."

// A line icon, drawn on a field of 24 × 24.
Item {
    id: icon

    property string name
    property color color: Theme.text
    property int size: 20

    readonly property var paths: ({
        "clip": "M19.5 11 L12 18.5 A4.6 4.6 0 0 1 5.5 12 L13 4.5 A3.1 3.1 0 0 1 17.4 8.9 L10 16.3 A1.5 1.5 0 0 1 7.8 14.1 L14 8",
        "microphone": "M12 3.5 A2.8 2.8 0 0 1 14.8 6.3 V11.5 A2.8 2.8 0 0 1 9.2 11.5 V6.3 A2.8 2.8 0 0 1 12 3.5 M6 11 C6 19 18 19 18 11 M12 17 V20.5",
        "play": "M8 5 L19 12 L8 19 Z",
        "pause": "M8.5 5.5 V18.5 M15.5 5.5 V18.5",
        "save": "M12 4 V15 M7 10.5 L12 15.5 L17 10.5 M4.5 19.5 H19.5",
        "plus": "M12 5 V19 M5 12 H19",
        "gear": "M4 7 H13 M17 7 H20 M4 17 H7 M11 17 H20 M15 4.5 A2.5 2.5 0 1 1 14.99 4.5 M9 14.5 A2.5 2.5 0 1 1 8.99 14.5",
        "search": "M10.5 4 A6.5 6.5 0 1 1 10.49 4 M15.5 15.5 L20.5 20.5",
        "people": "M9 4.5 A3.5 3.5 0 1 1 8.99 4.5 M2.5 20 C2.5 12 15.5 12 15.5 20 M16 5 A3.3 3.3 0 0 1 16 11.4 M18 14.6 C20.3 15.4 21.5 17.2 21.5 20",
        "send": "M4 12 L20 4 L14 20 L11 13 Z M11 13 L20 4",
        "reply": "M9 6 L4 11 L9 16 M4 11 H14 C18 11 20 13 20 18",
        "smile": "M12 3.5 A8.5 8.5 0 1 1 11.99 3.5 M8.5 14 C9.5 16.5 14.5 16.5 15.5 14 M9 9 V10 M15 9 V10",
        "trash": "M5 7 H19 M9 7 V4.5 H15 V7 M7 7 L8 20 H16 L17 7 M10.5 10.5 V16.5 M13.5 10.5 V16.5",
        "copy": "M9 9 H19 V20 H9 Z M15 9 V4 H5 V15 H9",
        "close": "M6 6 L18 18 M18 6 L6 18",
        "back": "M14 5 L7 12 L14 19",
        "down": "M5 9 L12 16 L19 9",
        "more": "M5 11.5 V12.5 M12 11.5 V12.5 M19 11.5 V12.5",
        "lock": "M6 11 H18 V20 H6 Z M8.5 11 V8 A3.5 3.5 0 0 1 15.5 8 V11",
        "unlock": "M6 11 H18 V20 H6 Z M8.5 11 V7.5 A3.5 3.5 0 0 1 15 5.8",
        "shield": "M12 3 L19.5 6 V11.5 C19.5 16 16.5 19.3 12 21 C7.5 19.3 4.5 16 4.5 11.5 V6 Z M8.7 12 L11.2 14.5 L15.5 9.7",
        "warning": "M12 4 L21 20 H3 Z M12 10 V14.5 M12 17 V17.5",
        "check": "M5 12.5 L10 17.5 L19 7",
        "hash": "M9.5 4 L7.5 20 M16.5 4 L14.5 20 M4.5 9 H20 M4 15 H19.5",
        "clock": "M12 3.5 A8.5 8.5 0 1 1 11.99 3.5 M12 7.5 V12 L15 14"
    })

    implicitWidth: size
    implicitHeight: size

    Shape {
        width: 24
        height: 24
        scale: icon.size / 24
        transformOrigin: Item.TopLeft
        layer.enabled: true
        layer.samples: 4
        // Drawn in the size it is shown in, and not scaled up afterwards.
        layer.textureSize: Qt.size(icon.size * Screen.devicePixelRatio, icon.size * Screen.devicePixelRatio)

        ShapePath {
            strokeColor: icon.color
            strokeWidth: 1.8
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathSvg { path: icon.paths[icon.name] || "" }
        }
    }
}
