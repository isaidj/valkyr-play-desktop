pragma ComponentBehavior: Bound

import QtQuick
import OpenNOW

Item {
    id: root
    objectName: "desktopValkyrDuoOverlay"
    readonly property var duo: typeof ValkyrDuo !== "undefined" ? ValkyrDuo : null
    visible: Boolean(duo && duo.active)

    ListModel { id: laserPingsModel }

    Connections {
        target: root.duo
        ignoreUnknownSignals: true
        function onLaserPingReceived(x, y, color, label, sender) {
            const id = Date.now() + Math.floor(Math.random() * 1000)
            laserPingsModel.append({
                pingId: id,
                nx: x,
                ny: y,
                pingColor: color,
                pingLabel: label,
                createdAt: Date.now()
            })
        }
    }

    Timer {
        interval: 250
        repeat: true
        running: laserPingsModel.count > 0
        onTriggered: {
            const cutoff = Date.now() - 2200
            for (let i = laserPingsModel.count - 1; i >= 0; --i) {
                if (laserPingsModel.get(i).createdAt < cutoff)
                    laserPingsModel.remove(i)
            }
        }
    }

    // Optional Laser Capture Surface (ONLY active when Host explicitly toggles Laser ON)
    MouseArea {
        anchors.fill: parent
        visible: Boolean(root.duo && root.duo.active && root.duo.laserMode)
        cursorShape: Qt.CrossCursor
        onPressed: mouse => {
            if (root.duo && root.width > 0 && root.height > 0) {
                root.duo.sendLaserPing(mouse.x / root.width, mouse.y / root.height)
            }
        }
    }

    // Glowing Animated Laser Pointer Ripples
    Repeater {
        model: laserPingsModel
        delegate: Item {
            id: pingDelegate
            required property double nx
            required property double ny
            required property string pingColor
            required property string pingLabel
            x: pingDelegate.nx * root.width
            y: pingDelegate.ny * root.height
            z: 10

            Rectangle {
                id: outerRing
                anchors.centerIn: parent
                width: 56; height: 56; radius: 28
                color: "transparent"
                border.color: pingDelegate.pingColor
                border.width: 3
                scale: 0.4
                opacity: 1.0
                SequentialAnimation on scale {
                    running: true
                    NumberAnimation { to: 1.85; duration: 1900; easing.type: Easing.OutCubic }
                }
                SequentialAnimation on opacity {
                    running: true
                    NumberAnimation { to: 0.0; duration: 2100; easing.type: Easing.InQuad }
                }
            }

            Rectangle {
                anchors.centerIn: parent
                width: 12; height: 12; radius: 6
                color: pingDelegate.pingColor
            }

            Rectangle {
                visible: pingDelegate.pingLabel.length > 0
                anchors.top: outerRing.bottom
                anchors.topMargin: 4
                anchors.horizontalCenter: parent.horizontalCenter
                width: labelTxt.implicitWidth + 14
                height: 22
                radius: 11
                color: "#DF090B11"
                border.color: pingDelegate.pingColor
                Text {
                    id: labelTxt
                    anchors.centerIn: parent
                    text: pingDelegate.pingLabel
                    color: "#FFFFFF"
                    font.pixelSize: 11
                    font.weight: Font.Bold
                }
            }
        }
    }

    // Compact Top-Center Valkyr Duo Status Pill
    Rectangle {
        id: statusPill
        anchors.top: parent.top
        anchors.topMargin: 16
        anchors.horizontalCenter: parent.horizontalCenter
        z: 15
        height: 36
        width: pillRow.implicitWidth + 24
        radius: 18
        color: "#D90C101C"
        border.color: !root.duo ? "#9910B981"
            : root.duo.mode === "copilot" ? "#998B5CF6"
            : root.duo.mode === "player2" ? "#9938BDF8"
            : root.duo.turn === "guest" ? "#9938BDF8" : "#9910B981"
        border.width: 1.2

        Row {
            id: pillRow
            anchors.centerIn: parent
            spacing: 10

            Rectangle {
                width: 8; height: 8; radius: 4
                anchors.verticalCenter: parent.verticalCenter
                color: (root.duo && root.duo.guestConnected)
                    ? (root.duo.turn === "guest" ? "#38BDF8" : "#10B981")
                    : "#F59E0B"
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: {
                    if (!root.duo) return ""
                    if (!root.duo.guestConnected)
                        return qsTr("Valkyr Duo · %1").arg(root.duo.roomCode)
                    if (root.duo.mode === "copilot")
                        return qsTr("Copiloto · %1").arg(root.duo.guestName || qsTr("Invitado"))
                    if (root.duo.mode === "player2")
                        return qsTr("Jugador 2 · %1").arg(root.duo.guestName || qsTr("Invitado"))
                    if (root.duo.turn === "guest") {
                        const who = root.duo.guestChar || root.duo.guestName || qsTr("Invitado")
                        return qsTr("Turno: %1").arg(who)
                    }
                    return root.duo.hostChar || qsTr("Tu turno")
                }
                color: "#F5F7FF"
                font.family: DesktopTokens.bodyFont
                font.pixelSize: 12
                font.weight: Font.Bold
            }

            Text {
                visible: Boolean(root.duo && root.duo.rttMs > 0)
                anchors.verticalCenter: parent.verticalCenter
                text: root.duo ? (root.duo.rttMs + " ms") : ""
                color: "#98A2BD"
                font.family: Theme.monoFont
                font.pixelSize: 11
            }

            Rectangle {
                visible: Boolean(root.duo && root.duo.guestConnected && root.duo.mode === "relay")
                width: handoffTxt.implicitWidth + 14
                height: 24
                radius: 12
                anchors.verticalCenter: parent.verticalCenter
                color: (root.duo && root.duo.turn === "guest") ? "#3810B981" : "#3838BDF8"
                border.color: (root.duo && root.duo.turn === "guest") ? "#8810B981" : "#8838BDF8"
                Text {
                    id: handoffTxt
                    anchors.centerIn: parent
                    text: (root.duo && root.duo.turn === "guest") ? qsTr("Recuperar") : qsTr("Ceder")
                    color: "#FFFFFF"
                    font.pixelSize: 11
                    font.weight: Font.Bold
                }
                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: if (root.duo) root.duo.toggleTurn()
                }
            }

            Rectangle {
                visible: Boolean(root.duo && root.duo.guestConnected)
                width: diceTxt.implicitWidth + 14
                height: 24
                radius: 12
                anchors.verticalCenter: parent.verticalCenter
                color: "#38FFD166"
                border.color: "#88FFD166"
                Text {
                    id: diceTxt
                    anchors.centerIn: parent
                    text: qsTr("Dados")
                    color: "#FFFFFF"
                    font.pixelSize: 11
                    font.weight: Font.Bold
                }
                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        if (root.duo) root.duo.openDice()
                    }
                }
            }

            Rectangle {
                width: laserTxt.implicitWidth + 14
                height: 24
                radius: 12
                anchors.verticalCenter: parent.verticalCenter
                color: (root.duo && root.duo.laserMode) ? "#55FF3B5C" : "#18FFFFFF"
                border.color: (root.duo && root.duo.laserMode) ? "#FF3B5C" : "#26FFFFFF"
                Text {
                    id: laserTxt
                    anchors.centerIn: parent
                    text: qsTr("Láser")
                    color: "#FFFFFF"
                    font.pixelSize: 11
                    font.weight: Font.Bold
                }
                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: if (root.duo) root.duo.toggleLaserMode()
                }
            }
        }
    }

    // Animated Turn Handoff / Panic Banner
    Rectangle {
        visible: Boolean(root.duo && root.duo.bannerMessage.length > 0)
        anchors.top: statusPill.bottom
        anchors.topMargin: 12
        anchors.horizontalCenter: parent.horizontalCenter
        z: 20
        width: bannerTxt.implicitWidth + 32
        height: 42
        radius: 14
        color: "#EC0F1422"
        border.color: root.duo ? root.duo.bannerAccent : "#10B981"
        border.width: 1.5
        Text {
            id: bannerTxt
            anchors.centerIn: parent
            text: root.duo ? root.duo.bannerMessage : ""
            color: "#FFFFFF"
            font.family: DesktopTokens.bodyFont
            font.pixelSize: 14
            font.weight: Font.Bold
        }
    }

    // Floating Control Request Toast (✋ Pedir mando)
    Rectangle {
        visible: Boolean(root.duo && root.duo.pendingRequestMessage.length > 0)
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 28
        anchors.horizontalCenter: parent.horizontalCenter
        z: 25
        width: reqRow.implicitWidth + 28
        height: 50
        radius: 16
        color: "#F2111626"
        border.color: "#AA38BDF8"
        border.width: 1.5

        Row {
            id: reqRow
            anchors.centerIn: parent
            spacing: 12

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: root.duo ? root.duo.pendingRequestMessage : ""
                color: "#FFFFFF"
                font.family: DesktopTokens.bodyFont
                font.pixelSize: 14
                font.weight: Font.Bold
            }

            Rectangle {
                width: acceptTxt.implicitWidth + 18
                height: 32
                radius: 10
                anchors.verticalCenter: parent.verticalCenter
                color: "#CC10B981"
                Text {
                    id: acceptTxt
                    anchors.centerIn: parent
                    text: qsTr("Ceder mando")
                    color: "#FFFFFF"
                    font.pixelSize: 12
                    font.weight: Font.Bold
                }
                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: if (root.duo) root.duo.respondControlRequest(true)
                }
            }

            Rectangle {
                width: declineTxt.implicitWidth + 16
                height: 32
                radius: 10
                anchors.verticalCenter: parent.verticalCenter
                color: "#22FFFFFF"
                Text {
                    id: declineTxt
                    anchors.centerIn: parent
                    text: qsTr("Espera")
                    color: "#CBD5E1"
                    font.pixelSize: 12
                    font.weight: Font.DemiBold
                }
                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: if (root.duo) root.duo.respondControlRequest(false)
                }
            }
        }
    }

    DesktopDuoDiceTable {
        anchors.fill: parent
        hostName: root.duo ? (root.duo.hostName || qsTr("Anfitrión")) : ""
        guestName: root.duo ? (root.duo.guestName || qsTr("Invitado")) : ""
    }
}
