import QtQuick
import "."

// The mark of Ferrix. Its colors are the same in every theme.
Image {
    property int size: 76

    width: size
    height: size
    // As large as it is shown: some phones cannot make smaller ones of a picture.
    sourceSize: Qt.size(Math.ceil(size * Screen.devicePixelRatio), Math.ceil(size * Screen.devicePixelRatio))
    source: "qrc:/ferrix/ui/logo.png"
    smooth: true
    Accessible.ignored: true
}
