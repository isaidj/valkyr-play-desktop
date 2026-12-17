pragma ComponentBehavior: Bound

import QtQuick

// Ripples where someone pointed with the Valkyr Duo laser (model rows: nx, ny, pingColor, pingLabel).
Item {
    id: root
    property alias model: pings.model
    enabled: false

    Repeater {
        id: pings
        delegate: Item {
            id: ping
            required property double nx
            required property double ny
            required property string pingColor
            required property string pingLabel
            x: ping.nx * root.width
            y: ping.ny * root.height

            Rectangle {
                id: ring
                anchors.centerIn: parent
                width: 56; height: 56; radius: 28
                color: "transparent"
                border.color: ping.pingColor
                border.width: 3
                scale: 0.4
                NumberAnimation on scale { to: 1.85; duration: 1900; easing.type: Easing.OutCubic }
                NumberAnimation on opacity { to: 0.0; duration: 2100; easing.type: Easing.InQuad }
            }
            Rectangle {
                anchors.centerIn: parent
                width: 12; height: 12; radius: 6
                color: ping.pingColor
            }
            Rectangle {
                visible: ping.pingLabel.length > 0
                anchors.top: ring.bottom
                anchors.topMargin: 4
                anchors.horizontalCenter: parent.horizontalCenter
                width: label.implicitWidth + 14
                height: 22
                radius: 11
                color: "#DF090B11"
                border.color: ping.pingColor
                Text {
                    id: label
                    anchors.centerIn: parent
                    text: ping.pingLabel
                    color: "#FFFFFF"
                    font.pixelSize: 11
                    font.weight: Font.Bold
                }
            }
        }
    }
}
