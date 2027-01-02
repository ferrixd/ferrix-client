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
        "phone": "M6.5 4 H9.5 L11 8.5 L8.8 10 C9.8 12.3 11.7 14.2 14 15.2 L15.5 13 L20 14.5 V17.5 C20 19 19 20 17.5 20 C10.5 20 4 13.5 4 6.5 C4 5 5 4 6.5 4",
        "hang-up": "M3.5 14.5 C3 9 8 8 12 8 C16 8 21 9 20.5 14.5 L16.2 14.8 L15.6 11.9 C13.4 11.2 10.6 11.2 8.4 11.9 L7.8 14.8 Z",
        "video": "M4 7 H15 V17 H4 Z M15 11 L20.5 7.5 V16.5 L15 13",
        "video-off": "M9 7 H15 V12.5 M15 11 L20.5 7.5 V16.5 L17 14.2 M14 17 H4 V7.5 M4 3.5 L20 20.5",
        "microphone-off": "M9.2 9.5 V11.5 A2.8 2.8 0 0 0 13.6 13.8 M14.8 10.5 V6.3 A2.8 2.8 0 0 0 9.5 5 M6 11 C6 16 11 18 15 16.2 M18 11 C18 12 17.8 13 17.3 13.8 M12 17 V20.5 M4 3.5 L20 20.5",
        "screen": "M3.5 5 H20.5 V16 H3.5 Z M9 20 H15 M12 16 V20 M12 13 V8 M9.5 10.3 L12 7.8 L14.5 10.3",
        "hand": "M7 12 V7 A1.3 1.3 0 0 1 9.6 7 V11 M9.6 10.5 V5 A1.3 1.3 0 0 1 12.2 5 V10.5 M12.2 10.5 V5.8 A1.3 1.3 0 0 1 14.8 5.8 V11 M14.8 11 V8 A1.3 1.3 0 0 1 17.4 8 V14.5 C17.4 18.5 15 20.5 12 20.5 C9 20.5 7.8 19 6.5 16.5 L4.6 13 A1.3 1.3 0 0 1 7 12",
        "key": "M12.5 16 A4.5 4.5 0 1 1 12.49 15.9 M11.2 12.8 L20 4 M16 8 L19 11",
        "pin": "M9 4 H15 L14.2 10 L17 13 H7 L9.8 10 Z M12 13 V20",
        "window": "M4 5 H20 V19 H4 Z M12 12 H18 V17 H12 Z",
        "maximize": "M4 9 V4 H9 M15 4 H20 V9 M20 15 V20 H15 M9 20 H4 V15",
        "minimize": "M9 4 V9 H4 M20 9 H15 V4 M15 20 V15 H20 M4 15 H9 V20",
        "grid": "M4 4 H10.5 V10.5 H4 Z M13.5 4 H20 V10.5 H13.5 Z M4 13.5 H10.5 V20 H4 Z M13.5 13.5 H20 V20 H13.5 Z",
        "move": "M12 3.5 V20.5 M3.5 12 H20.5 M9.5 6 L12 3.5 L14.5 6 M9.5 18 L12 20.5 L14.5 18 M6 9.5 L3.5 12 L6 14.5 M18 9.5 L20.5 12 L18 14.5",
        "eye": "M3 12 C6.5 5.5 17.5 5.5 21 12 C17.5 18.5 6.5 18.5 3 12 M12 9.2 A2.8 2.8 0 1 1 11.99 9.2",
        "speaker": "M4 9.5 H7.5 L12 5.5 V18.5 L7.5 14.5 H4 Z M15 9 C16.8 10.5 16.8 13.5 15 15 M17.5 6.5 C21 9.5 21 14.5 17.5 17.5",
        "speaker-off": "M4 9.5 H7.5 L12 5.5 V18.5 L7.5 14.5 H4 Z M15.5 9.5 L20.5 14.5 M20.5 9.5 L15.5 14.5",
        "clip": "M19.5 11 L12 18.5 A4.6 4.6 0 0 1 5.5 12 L13 4.5 A3.1 3.1 0 0 1 17.4 8.9 L10 16.3 A1.5 1.5 0 0 1 7.8 14.1 L14 8",
        "microphone": "M12 3.5 A2.8 2.8 0 0 1 14.8 6.3 V11.5 A2.8 2.8 0 0 1 9.2 11.5 V6.3 A2.8 2.8 0 0 1 12 3.5 M6 11 C6 19 18 19 18 11 M12 17 V20.5",
        "play": "M8 5 L19 12 L8 19 Z",
        "pause": "M8.5 5.5 V18.5 M15.5 5.5 V18.5",
        "save": "M12 4 V15 M7 10.5 L12 15.5 L17 10.5 M4.5 19.5 H19.5",
        "plus": "M12 5 V19 M5 12 H19",
        "gear": "M4 7 H13 M17 7 H20 M4 17 H7 M11 17 H20 M15 4.5 A2.5 2.5 0 1 1 14.99 4.5 M9 14.5 A2.5 2.5 0 1 1 8.99 14.5",
        "search": "M10.5 4 A6.5 6.5 0 1 1 10.49 4 M15.5 15.5 L20.5 20.5",
        "people": "M9 4.5 A3.5 3.5 0 1 1 8.99 4.5 M2.5 20 C2.5 12 15.5 12 15.5 20 M16 5 A3.3 3.3 0 0 1 16 11.4 M18 14.6 C20.3 15.4 21.5 17.2 21.5 20",
        "person": "M12 4 A4 4 0 1 1 11.99 4 M4.5 20.5 C4.5 12.5 19.5 12.5 19.5 20.5",
        "chat": "M4.5 5 H19.5 A1.5 1.5 0 0 1 21 6.5 V15.5 A1.5 1.5 0 0 1 19.5 17 H11 L6.5 20.5 V17 H4.5 A1.5 1.5 0 0 1 3 15.5 V6.5 A1.5 1.5 0 0 1 4.5 5 M7.5 9.3 H16.5 M7.5 12.7 H13",
        "send": "M4 12 L20 4 L14 20 L11 13 Z M11 13 L20 4",
        "reply": "M9 6 L4 11 L9 16 M4 11 H14 C18 11 20 13 20 18",
        "forward": "M14 6 L20 12 L14 18 M20 12 H9 C6 12 4 14 4 18",
        "smile": "M12 3.5 A8.5 8.5 0 1 1 11.99 3.5 M8.5 14 C9.5 16.5 14.5 16.5 15.5 14 M9 9 V10 M15 9 V10",
        "trash": "M5 7 H19 M9 7 V4.5 H15 V7 M7 7 L8 20 H16 L17 7 M10.5 10.5 V16.5 M13.5 10.5 V16.5",
        "share": "M12 3.5 V15 M7.5 8 L12 3.5 L16.5 8 M5 12 V20 H19 V12",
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
        "inbox": "M4 13 L6.5 5 H17.5 L20 13 V19 H4 Z M4 13 H9 C9 16 15 16 15 13 H20",
        "star": "M12 4 L14.5 9.3 L20 10 L16 14 L17 19.5 L12 16.8 L7 19.5 L8 14 L4 10 L9.5 9.3 Z",
        "bookmark": "M7 4 H17 V20 L12 15.5 L7 20 Z",
        "silent": "M8 7.5 C7.5 8.4 7.5 9.4 7.5 10.5 C7.5 13 7.5 15 6 16.5 H16.5 M10 4.9 C13.5 3.4 16.5 6.5 16.5 10.5 V12 M10 19.5 H14 M4 3.5 L20 20.5",
        "folder": "M3.5 6 H9.5 L11.5 8.5 H20.5 V19 H3.5 Z",
        "archive": "M4 5 H20 V9 H4 Z M5.5 9 V19.5 H18.5 V9 M10 12.5 H14",
        "right": "M9 5 L16 12 L9 19",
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
