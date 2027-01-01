import QtQuick
import "."

// Plain text. Nothing in it is taken as markup.
Text {
    color: Theme.text
    font.pixelSize: Theme.fontSize
    textFormat: Text.PlainText
    wrapMode: Text.Wrap
    Accessible.role: Accessible.StaticText
    Accessible.name: text
}
