pragma ComponentBehavior: Bound

import QtQuick
import OpenNOW

// Host side of Valkyr Duo over the game. No buttons stay on screen: turn changes run a light
// along the screen edge, short notices appear at the top and go away, and every action
// (ceder/recuperar, dados, láser, responder) lives in Ctrl+G › Valkyr Duo.
Item {
    id: root
    objectName: "desktopValkyrDuoOverlay"
    readonly property var duo: typeof ValkyrDuo !== "undefined" ? ValkyrDuo : null
    readonly property bool live: Boolean(duo && duo.active)
    readonly property bool relayTurns: Boolean(live && duo.guestConnected && duo.mode === "relay")
    readonly property string guestLabel: duo ? (duo.guestName || qsTr("Invitado")) : ""
    readonly property string turnKey: !relayTurns ? "" : duo.turn
    readonly property color mineColor: Theme.mediaAccent
    readonly property color theirsColor: "#E6EAF5"
    readonly property string menuShortcut: Qt.platform.os === "osx" ? "⌘G" : "Ctrl+G"
    visible: live

    ListModel { id: laserPingsModel }

    onTurnKeyChanged: {
        if (turnKey === "") return
        const mine = turnKey === "host"
        edge.sweep(mine ? mineColor : theirsColor)
        toast.show(mine ? qsTr("Tu turno") : qsTr("Turno de %1").arg(duo.guestChar || root.guestLabel),
            "", mine ? mineColor : theirsColor)
    }

    Connections {
        target: root.duo
        ignoreUnknownSignals: true
        function onLaserPingReceived(x, y, color, label, sender) {
            laserPingsModel.append({
                nx: x, ny: y, pingColor: color, pingLabel: label, createdAt: Date.now()
            })
        }
        function onBannerChanged() {
            if (root.duo && root.duo.bannerMessage.length > 0)
                toast.show(root.duo.bannerMessage, "", root.duo.bannerAccent || root.mineColor, 3200)
        }
        function onStateChanged() { root.syncPresence() }
    }

    // Joins and leaves get one short notice each.
    property bool lastGuestConnected: false
    property bool lastActive: false
    function syncPresence() {
        if (!duo) return
        if (duo.active && !lastActive)
            toast.show(qsTr("Sala %1 abierta").arg(duo.roomCode), qsTr("esperando invitado"), mineColor, 3200)
        else if (duo.guestConnected && !lastGuestConnected)
            toast.show(qsTr("%1 se unió").arg(guestLabel), menuShortcut + " " + qsTr("para el menú Duo"), mineColor, 3200)
        else if (!duo.guestConnected && lastGuestConnected && duo.active)
            toast.show(qsTr("%1 salió").arg(guestLabel), "", theirsColor, 3200)
        lastActive = duo.active
        lastGuestConnected = duo.guestConnected
    }
    Component.onCompleted: { lastActive = Boolean(duo && duo.active); lastGuestConnected = Boolean(duo && duo.guestConnected) }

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

    // Laser capture, only while the host turned the laser on from the Duo menu.
    MouseArea {
        anchors.fill: parent
        visible: Boolean(root.live && root.duo.laserMode)
        cursorShape: Qt.CrossCursor
        onPressed: mouse => {
            if (root.duo && root.width > 0 && root.height > 0)
                root.duo.sendLaserPing(mouse.x / root.width, mouse.y / root.height)
        }
    }

    DuoLaserPings {
        anchors.fill: parent
        model: laserPingsModel
        z: 10
    }

    DuoEdgeGlow {
        id: edge
        anchors.fill: parent
        z: 12
        // You are watching while the guest plays.
        resting: root.relayTurns && root.duo.turn === "guest"
        restColor: root.theirsColor
    }

    DuoToast {
        id: toast
        anchors.top: parent.top
        anchors.topMargin: 18
        anchors.horizontalCenter: parent.horizontalCenter
        z: 20
    }

    // The guest asks for the controls: small card at the top, answered here with the mouse or
    // from Ctrl+G (the menu opens on the answer). It never covers the middle of the game.
    Rectangle {
        id: requestCard
        objectName: "duoControlRequestToast"
        readonly property bool shown: Boolean(root.duo && root.duo.pendingRequestMessage.length > 0)
        anchors.top: parent.top
        anchors.topMargin: toast.shown ? 66 : 18
        anchors.horizontalCenter: parent.horizontalCenter
        z: 25
        width: reqRow.implicitWidth + 24
        height: 44
        radius: 22
        color: "#F00E1018"
        border.width: 1
        border.color: Qt.rgba(root.mineColor.r, root.mineColor.g, root.mineColor.b, 0.55)
        opacity: shown ? 1 : 0
        visible: opacity > 0
        Behavior on opacity { NumberAnimation { duration: DesktopTokens.motionDuration } }
        Behavior on anchors.topMargin { NumberAnimation { duration: DesktopTokens.motionDuration } }
        onShownChanged: if (shown) edge.sweep(root.theirsColor)

        Row {
            id: reqRow
            anchors.centerIn: parent
            spacing: 10
            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: root.duo ? root.duo.pendingRequestMessage : ""
                color: Theme.mediaForeground
                font.family: DesktopTokens.bodyFont
                font.pixelSize: 13
                font.weight: Font.Bold
            }
            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: root.menuShortcut
                color: Theme.mediaMuted
                font.family: DesktopTokens.monoFont
                font.pixelSize: 11
                font.weight: Font.Bold
            }
            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                width: acceptTxt.implicitWidth + 20
                height: 28
                radius: 14
                color: acceptHover.hovered ? Qt.lighter(root.mineColor, 1.12) : root.mineColor
                Text {
                    id: acceptTxt
                    anchors.centerIn: parent
                    text: qsTr("Ceder")
                    color: Theme.contrastText(root.mineColor)
                    font.family: DesktopTokens.bodyFont
                    font.pixelSize: 12
                    font.weight: Font.Bold
                }
                HoverHandler { id: acceptHover; cursorShape: Qt.PointingHandCursor }
                TapHandler { onTapped: if (root.duo) root.duo.respondControlRequest(true) }
            }
            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                width: declineTxt.implicitWidth + 20
                height: 28
                radius: 14
                color: declineHover.hovered ? "#33FFFFFF" : "#1FFFFFFF"
                Text {
                    id: declineTxt
                    anchors.centerIn: parent
                    text: qsTr("Ahora no")
                    color: Theme.mediaForeground
                    font.family: DesktopTokens.bodyFont
                    font.pixelSize: 12
                    font.weight: Font.DemiBold
                }
                HoverHandler { id: declineHover; cursorShape: Qt.PointingHandCursor }
                TapHandler { onTapped: if (root.duo) root.duo.respondControlRequest(false) }
            }
        }
    }

    DesktopDuoDiceTable {
        anchors.fill: parent
        hostName: root.duo ? (root.duo.hostName || qsTr("Anfitrión")) : ""
        guestName: root.duo ? (root.duo.guestName || qsTr("Invitado")) : ""
    }
}
