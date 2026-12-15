import QtQuick
import "DuoAvatarCatalog.js" as Catalog

// One round profile picture cut from the shared Duo avatar atlas.
// Unknown or empty ids fall back to the first letter of `fallbackName`.
Item {
    id: root
    property string avatarId: ""
    property string fallbackName: ""
    property color ringColor: "#33FFFFFF"
    property int ringWidth: 2
    implicitWidth: 48
    implicitHeight: 48

    readonly property int index: Catalog.indexOf(avatarId)

    Rectangle {
        anchors.fill: parent
        radius: width / 2
        color: root.index < 0 ? "#2A3248" : "transparent"
        border.width: root.ringWidth
        border.color: root.ringColor
        z: 1
    }

    Image {
        anchors.fill: parent
        anchors.margins: root.ringWidth
        visible: root.index >= 0
        source: "qrc:/qt/qml/OpenNOW/res/duo/duo-avatars.png"
        sourceClipRect: root.index < 0 ? Qt.rect(0, 0, 0, 0)
            : Qt.rect((root.index % Catalog.cols) * Catalog.cell, Math.floor(root.index / Catalog.cols) * Catalog.cell,
                      Catalog.cell, Catalog.cell)
        fillMode: Image.PreserveAspectFit
        smooth: true
        mipmap: true
        asynchronous: false
    }

    Text {
        anchors.centerIn: parent
        z: 2
        visible: root.index < 0
        text: (root.fallbackName.trim().charAt(0) || "?").toUpperCase()
        color: "#F5F7FF"
        font.pixelSize: Math.round(root.height * 0.42)
        font.weight: Font.Black
    }
}
