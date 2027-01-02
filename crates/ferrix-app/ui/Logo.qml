import QtQuick
import "."

// The mark of Ferrix. Its colors are the same in every theme.
Image {
    property int size: 76

    width: size
    height: size
    sourceSize: Qt.size(256, 256)
    source: "qrc:/ferrix/ui/logo.png"
    smooth: true
    mipmap: true
    Accessible.ignored: true
}
