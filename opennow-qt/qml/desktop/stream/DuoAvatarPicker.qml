pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import OpenNOW
import "DuoAvatarCatalog.js" as Catalog

// Grid of every Duo profile picture. Emits `picked(id)` and closes.
Popup {
    id: root
    property string selectedId: ""
    signal picked(string id)

    modal: true
    focus: true
    padding: 0
    width: Math.min(parent ? parent.width - 40 : 520, 520)
    height: Math.min(parent ? parent.height - 60 : 560, 560)
    x: parent ? (parent.width - width) / 2 : 0
    y: parent ? (parent.height - height) / 2 : 0
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside

    background: Rectangle {
        radius: 22
        color: "#121729"
        border.width: 1
        border.color: "#24FFFFFF"
    }

    contentItem: Item {
        Text {
            id: title
            x: 20
            y: 18
            text: qsTr("Elige tu foto")
            color: "#F5F7FF"
            font.family: DesktopTokens.displayFont
            font.pixelSize: 20
            font.weight: Font.Black
        }

        GridView {
            id: grid
            anchors.fill: parent
            anchors.topMargin: 60
            anchors.margins: 14
            clip: true
            readonly property int columns: Math.max(3, Math.floor(width / 84))
            cellWidth: Math.floor(width / columns)
            cellHeight: cellWidth
            model: Catalog.ids
            keyNavigationEnabled: true
            currentIndex: Math.max(0, Catalog.indexOf(root.selectedId))
            focus: true
            Keys.onReturnPressed: { root.picked(Catalog.ids[currentIndex]); root.close() }
            Keys.onEnterPressed: { root.picked(Catalog.ids[currentIndex]); root.close() }

            delegate: Item {
                id: cellItem
                required property string modelData
                required property int index
                width: grid.cellWidth
                height: grid.cellHeight
                readonly property bool chosen: modelData === root.selectedId
                DuoAvatar {
                    anchors.centerIn: parent
                    width: parent.width - 12
                    height: width
                    avatarId: cellItem.modelData
                    ringWidth: cellItem.chosen || grid.currentIndex === cellItem.index ? 3 : 0
                    ringColor: cellItem.chosen ? "#FFB020" : "#88FFFFFF"
                    scale: hover.hovered ? 1.06 : 1.0
                    Behavior on scale { NumberAnimation { duration: 110 } }
                }
                HoverHandler { id: hover; cursorShape: Qt.PointingHandCursor }
                TapHandler {
                    onTapped: {
                        root.picked(cellItem.modelData)
                        root.close()
                    }
                }
            }
        }
    }
}
