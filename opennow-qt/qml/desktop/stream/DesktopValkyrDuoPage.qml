pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import OpenNOW
import "DuoAvatarCatalog.js" as Catalog

FocusScope {
    id: root
    objectName: "streamValkyrDuoPage"
    width: 456
    height: 868
    property bool active: false
    property bool controllerHints: false
    signal backRequested()
    signal resumeRequested()

    readonly property var duo: typeof ValkyrDuo !== "undefined" ? ValkyrDuo : ({
        active: false, guestConnected: false, guestName: "", roomCode: "", inviteUrl: "",
        qrRows: [], transportPath: "lan", mode: "relay", turn: "host",
        videoMode: "webrtc", allowGuestKbMouse: false, rttMs: -1, relayUrl: "", lastError: ""
    })
    readonly property var game: ShellStore.selectedGame || ({})
    readonly property string gameTitle: String(game.title || qsTr("Sesión en vivo"))
    property bool useCloudRelay: String(duo.relayUrl || "").length > 0
    property bool connectionSettingsExpanded: String(duo.relayUrl || "").length === 0
    property bool advancedOptionsExpanded: false
    property string copiedNotice: ""

    Component.onCompleted: {
        if (root.duo.setMyAvatar && !root.duo.myAvatar)
            root.duo.setMyAvatar(Catalog.randomId())
    }

    DuoAvatarPicker {
        id: hostAvatarPicker
        parent: Overlay.overlay
        selectedId: root.duo.myAvatar || ""
        onPicked: (id) => { if (root.duo.setMyAvatar) root.duo.setMyAvatar(id) }
    }

    Timer {
        id: copiedTimer
        interval: 2200
        onTriggered: root.copiedNotice = ""
    }

    function focusFirst() {
        backBtn.forceActiveFocus()
    }

    function copyAndFlash(text, label) {
        if (AppController.writeClipboardText(text)) {
            root.copiedNotice = label
            copiedTimer.restart()
        }
    }

    function buildWhatsAppInvite() {
        return qsTr("Únete a mi partida en Valkyr Duo (%1)\nCódigo: %2\nEnlace: %3")
            .arg(root.gameTitle)
            .arg(root.duo.roomCode)
            .arg(root.duo.inviteUrl)
    }

    Column {
        anchors.fill: parent
        anchors.margins: 20
        spacing: 14

        // Header
        Row {
            width: parent.width
            spacing: 12

            DesktopStreamDrawerButton {
                id: backBtn
                width: 38
                height: 38
                radius: 10
                text: qsTr("Volver")
                fill: "#14FFFFFF"
                hoverFill: "#26FFFFFF"
                edge: "#22FFFFFF"
                onClicked: root.backRequested()
                Text {
                    anchors.centerIn: parent
                    text: "←"
                    color: DesktopTokens.textHigh
                    font.pixelSize: 16
                    font.weight: Font.Bold
                }
            }

            DuoAvatar {
                id: guestFace
                visible: root.duo.active && root.duo.guestConnected
                width: visible ? 38 : 0
                height: 38
                anchors.verticalCenter: parent.verticalCenter
                avatarId: root.duo.guestAvatar || ""
                fallbackName: root.duo.guestName || "I"
                ringColor: "#6EE7B7"
            }

            Column {
                width: parent.width - 52 - (guestFace.visible ? guestFace.width + 12 : 0)
                anchors.verticalCenter: parent.verticalCenter
                spacing: 2
                Text {
                    text: "Valkyr Duo"
                    color: DesktopTokens.textHigh
                    font.family: DesktopTokens.bodyFont
                    font.pixelSize: 18
                    font.weight: Font.Bold
                }
                Text {
                    text: root.duo.active
                        ? (root.duo.guestConnected
                            ? qsTr("Conectado con %1 · %2").arg(root.duo.guestName || qsTr("Invitado")).arg(root.duo.rttMs > 0 ? root.duo.rttMs + " ms" : root.duo.transportPath.toUpperCase())
                            : qsTr("Sala %1 lista · Esperando invitado").arg(root.duo.roomCode))
                        : qsTr("Comparte pantalla y mando con código o QR")
                    color: root.duo.guestConnected ? "#6EE7B7" : DesktopTokens.textMuted
                    font.family: DesktopTokens.bodyFont
                    font.pixelSize: 12
                    elide: Text.ElideRight
                    width: parent.width
                }
            }
        }

        Flickable {
            width: parent.width
            height: parent.height - 62
            contentWidth: width
            contentHeight: contentCol.implicitHeight + 24
            clip: true

            Column {
                id: contentCol
                width: parent.width
                spacing: 12

                // Error Banner
                Rectangle {
                    visible: root.duo.lastError.length > 0
                    width: parent.width
                    height: errText.implicitHeight + 18
                    radius: 12
                    color: "#28FF3B5C"
                    border.color: "#80FF3B5C"
                    Text {
                        id: errText
                        anchors.fill: parent
                        anchors.margins: 9
                        text: root.duo.lastError
                        color: "#FECACA"
                        font.pixelSize: 12
                        wrapMode: Text.WordWrap
                    }
                }

                // Active Room Card (Code + Scannable QR + Copy buttons)
                Rectangle {
                    visible: root.duo.active
                    width: parent.width
                    height: roomCol.implicitHeight + 24
                    radius: 16
                    color: "#16FFFFFF"
                    border.color: "#38FFFFFF"

                    Column {
                        id: roomCol
                        anchors.fill: parent
                        anchors.margins: 12
                        spacing: 10

                        Row {
                            width: parent.width
                            spacing: 10
                            Column {
                                width: parent.width - 120
                                spacing: 2
                                Text {
                                    text: qsTr("CÓDIGO DE SALA")
                                    color: DesktopTokens.textMuted
                                    font.pixelSize: 10
                                    font.weight: Font.Bold
                                    font.letterSpacing: 1.2
                                }
                                Text {
                                    text: root.duo.roomCode
                                    color: DesktopTokens.textHigh
                                    font.family: Theme.monoFont
                                    font.pixelSize: 28
                                    font.weight: Font.Bold
                                    font.letterSpacing: 4
                                }
                            }
                            DesktopStreamDrawerButton {
                                width: 108
                                height: 36
                                radius: 10
                                anchors.verticalCenter: parent.verticalCenter
                                fill: "#30FF3B5C"
                                hoverFill: "#4DFF3B5C"
                                edge: "#66FF3B5C"
                                text: qsTr("Cerrar sala")
                                onClicked: root.duo.stopHost()
                                Text {
                                    anchors.centerIn: parent
                                    text: qsTr("Cerrar sala")
                                    color: "#FECACA"
                                    font.pixelSize: 12
                                    font.weight: Font.Bold
                                }
                            }
                        }

                        // Scannable QR Code for instant mobile join
                        Rectangle {
                            visible: root.duo.qrRows && root.duo.qrRows.length > 0
                            anchors.horizontalCenter: parent.horizontalCenter
                            width: 156
                            height: 156
                            radius: 12
                            color: "#FFFFFF"

                            Canvas {
                                id: qrCanvas
                                anchors.fill: parent
                                anchors.margins: 10
                                property var rows: root.duo.qrRows || []
                                onRowsChanged: requestPaint()
                                onPaint: {
                                    const ctx = getContext("2d")
                                    ctx.fillStyle = "#FFFFFF"
                                    ctx.fillRect(0, 0, width, height)
                                    if (!rows || rows.length === 0) return
                                    const n = rows.length
                                    const cell = width / n
                                    ctx.fillStyle = "#090B11"
                                    for (let y = 0; y < n; ++y) {
                                        const line = String(rows[y])
                                        for (let x = 0; x < line.length; ++x) {
                                            if (line.charAt(x) === "1") {
                                                ctx.fillRect(
                                                    Math.floor(x * cell),
                                                    Math.floor(y * cell),
                                                    Math.ceil(cell),
                                                    Math.ceil(cell)
                                                )
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        Text {
                            visible: root.duo.qrRows && root.duo.qrRows.length > 0
                            width: parent.width
                            horizontalAlignment: Text.AlignHCenter
                            text: qsTr("Escanea este QR desde el celular para entrar sin escribir nada")
                            color: DesktopTokens.textMuted
                            font.pixelSize: 11
                            wrapMode: Text.WordWrap
                        }

                        DesktopStreamDrawerButton {
                            width: parent.width
                            height: 40
                            radius: 10
                            fill: "#DDFF3B5C"
                            hoverFill: "#FFFF4D6B"
                            edge: "#44FFFFFF"
                            text: qsTr("Copiar invitación para compartir")
                            onClicked: root.copyAndFlash(root.buildWhatsAppInvite(), qsTr("Invitación copiada · Pégala en WhatsApp o Discord"))
                            Text {
                                anchors.centerIn: parent
                                text: qsTr("Copiar invitación")
                                color: "#FFFFFF"
                                font.pixelSize: 13
                                font.weight: Font.Bold
                            }
                        }

                        Row {
                            width: parent.width
                            spacing: 8
                            DesktopStreamDrawerButton {
                                width: (parent.width - 8) / 2
                                height: 34
                                radius: 10
                                fill: "#18FFFFFF"
                                hoverFill: "#2AFFFFFF"
                                edge: "#28FFFFFF"
                                text: qsTr("Solo enlace")
                                onClicked: root.copyAndFlash(root.duo.inviteUrl, qsTr("Enlace copiado"))
                                Text {
                                    anchors.centerIn: parent
                                    text: qsTr("Copiar enlace")
                                    color: DesktopTokens.textHigh
                                    font.pixelSize: 12
                                    font.weight: Font.DemiBold
                                }
                            }
                            DesktopStreamDrawerButton {
                                width: (parent.width - 8) / 2
                                height: 34
                                radius: 10
                                fill: "#18FFFFFF"
                                hoverFill: "#2AFFFFFF"
                                edge: "#28FFFFFF"
                                text: qsTr("Solo código")
                                onClicked: root.copyAndFlash(root.duo.roomCode, qsTr("Código copiado"))
                                Text {
                                    anchors.centerIn: parent
                                    text: qsTr("Copiar código")
                                    color: DesktopTokens.textHigh
                                    font.pixelSize: 12
                                    font.weight: Font.DemiBold
                                }
                            }
                        }

                        Text {
                            visible: root.copiedNotice.length > 0
                            text: root.copiedNotice
                            color: "#6EE7B7"
                            font.pixelSize: 11
                            font.weight: Font.DemiBold
                        }
                    }
                }

                // Start Room Setup (when inactive)
                Rectangle {
                    visible: !root.duo.active
                    width: parent.width
                    height: setupCol.implicitHeight + 24
                    radius: 16
                    color: "#12FFFFFF"
                    border.color: "#1FFFFFFF"

                    Column {
                        id: setupCol
                        anchors.fill: parent
                        anchors.margins: 12
                        spacing: 10

                        // Who the guest will see: own picture and name.
                        Row {
                            objectName: "duoHostProfileRow"
                            width: parent.width
                            spacing: 10
                            Item {
                                width: 48
                                height: 48
                                DuoAvatar {
                                    anchors.fill: parent
                                    avatarId: root.duo.myAvatar || ""
                                    fallbackName: hostNameField.text
                                    ringColor: hostAvatarHover.hovered ? "#FFB020" : "#33FFFFFF"
                                }
                                HoverHandler { id: hostAvatarHover; cursorShape: Qt.PointingHandCursor }
                                TapHandler { onTapped: hostAvatarPicker.open() }
                                Accessible.role: Accessible.Button
                                Accessible.name: qsTr("Elegir tu foto de perfil")
                            }
                            TextField {
                                id: hostNameField
                                width: parent.width - 58
                                height: 40
                                anchors.verticalCenter: parent.verticalCenter
                                maximumLength: 24
                                text: root.duo.hostName === "Anfitrión" ? "" : (root.duo.hostName || "")
                                placeholderText: qsTr("Tu nombre (lo verá tu invitado)")
                                color: "#F5F7FF"
                                placeholderTextColor: "#707B97"
                                font.pixelSize: 13
                                selectByMouse: true
                                background: Rectangle {
                                    radius: 10
                                    color: "#090C15"
                                    border.width: hostNameField.activeFocus ? 2 : 1
                                    border.color: hostNameField.activeFocus ? "#FF3B5C" : "#2A3248"
                                }
                                onTextEdited: if (root.duo.setHostName) root.duo.setHostName(text)
                            }
                        }

                        DesktopStreamDrawerButton {
                            width: parent.width
                            height: 44
                            radius: 12
                            fill: "#DDFF3B5C"
                            hoverFill: "#FFFF4D6B"
                            edge: "#55FFFFFF"
                            text: qsTr("Crear sala")
                            onClicked: root.duo.startHost(root.gameTitle, root.useCloudRelay && String(root.duo.relayUrl || "").length > 0)
                            Text {
                                anchors.centerIn: parent
                                text: (root.useCloudRelay && String(root.duo.relayUrl || "").length > 0)
                                    ? qsTr("Crear sala (Internet)")
                                    : qsTr("Crear sala (Red local / Tailscale)")
                                color: "#FFFFFF"
                                font.pixelSize: 14
                                font.weight: Font.Bold
                            }
                        }

                        // Collapsible connection configuration
                        Rectangle {
                            width: parent.width
                            height: connHeader.height + (root.connectionSettingsExpanded ? connBody.implicitHeight + 12 : 0)
                            radius: 10
                            color: "#0CFFFFFF"
                            border.color: "#1AFFFFFF"

                            Item {
                                id: connHeader
                                width: parent.width
                                height: 34
                                Text {
                                    anchors.left: parent.left
                                    anchors.leftMargin: 10
                                    anchors.right: connArrow.left
                                    anchors.rightMargin: 8
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: String(root.duo.relayUrl || "").length > 0
                                        ? qsTr("Conexión: Internet lista (editar)")
                                        : qsTr("Configurar servidor en la nube (casas distintas)")
                                    color: String(root.duo.relayUrl || "").length > 0 ? "#6EE7B7" : DesktopTokens.textMuted
                                    font.pixelSize: 11
                                    font.weight: Font.DemiBold
                                    elide: Text.ElideRight
                                }
                                Text {
                                    id: connArrow
                                    anchors.right: parent.right
                                    anchors.rightMargin: 10
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: root.connectionSettingsExpanded ? "▴" : "▾"
                                    color: DesktopTokens.textMuted
                                    font.pixelSize: 12
                                }
                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: root.connectionSettingsExpanded = !root.connectionSettingsExpanded
                                }
                            }

                            Column {
                                id: connBody
                                visible: root.connectionSettingsExpanded
                                anchors.top: connHeader.bottom
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.margins: 10
                                anchors.topMargin: 2
                                spacing: 8

                                Row {
                                    width: parent.width
                                    spacing: 8
                                    DesktopStreamDrawerButton {
                                        width: (parent.width - 8) / 2
                                        height: 34
                                        radius: 8
                                        checked: root.useCloudRelay
                                        fill: checked ? "#338B5CF6" : "#10FFFFFF"
                                        hoverFill: checked ? "#448B5CF6" : "#1DFFFFFF"
                                        edge: checked ? "#888B5CF6" : "#1CFFFFFF"
                                        text: qsTr("Internet")
                                        onClicked: root.useCloudRelay = true
                                        Text {
                                            anchors.centerIn: parent
                                            text: qsTr("Internet")
                                            color: DesktopTokens.textHigh
                                            font.pixelSize: 12
                                            font.weight: Font.Bold
                                        }
                                    }
                                    DesktopStreamDrawerButton {
                                        width: (parent.width - 8) / 2
                                        height: 34
                                        radius: 8
                                        checked: !root.useCloudRelay
                                        fill: checked ? "#3338BDF8" : "#10FFFFFF"
                                        hoverFill: checked ? "#4438BDF8" : "#1DFFFFFF"
                                        edge: checked ? "#8838BDF8" : "#1CFFFFFF"
                                        text: qsTr("Red local / Tailscale")
                                        onClicked: root.useCloudRelay = false
                                        Text {
                                            anchors.centerIn: parent
                                            text: qsTr("Red local")
                                            color: DesktopTokens.textHigh
                                            font.pixelSize: 12
                                            font.weight: Font.Bold
                                        }
                                    }
                                }

                                Column {
                                    visible: root.useCloudRelay
                                    width: parent.width
                                    spacing: 4
                                    Text {
                                        text: qsTr("Servidor de sala (se guarda una sola vez)")
                                        color: DesktopTokens.textMuted
                                        font.pixelSize: 11
                                    }
                                    TextField {
                                        id: relayField
                                        width: parent.width
                                        height: 36
                                        text: root.duo.relayUrl
                                        placeholderText: "https://valkyr-duo-relay.tu-cuenta.workers.dev"
                                        color: DesktopTokens.textHigh
                                        placeholderTextColor: DesktopTokens.textMuted
                                        font.pixelSize: 12
                                        background: Rectangle {
                                            radius: 8
                                            color: "#16090B11"
                                            border.color: relayField.activeFocus ? "#FF3B5C" : "#24FFFFFF"
                                        }
                                        onEditingFinished: root.duo.setRelayUrl(text)
                                        onTextEdited: root.duo.setRelayUrl(text)
                                    }
                                }
                            }
                        }
                    }
                }

                // Control Mode Selector
                Rectangle {
                    width: parent.width
                    height: modeCol.implicitHeight + 22
                    radius: 14
                    color: "#10FFFFFF"
                    border.color: "#1BFFFFFF"

                    Column {
                        id: modeCol
                        anchors.fill: parent
                        anchors.margins: 11
                        spacing: 8

                        Text {
                            text: qsTr("Modo de control")
                            color: DesktopTokens.textHigh
                            font.pixelSize: 13
                            font.weight: Font.Bold
                        }

                        Row {
                            width: parent.width
                            spacing: 6
                            Repeater {
                                model: [
                                    { id: "relay", label: "Relevo" },
                                    { id: "copilot", label: "Copiloto" },
                                    { id: "player2", label: "Jugador 2" }
                                ]
                                delegate: DesktopStreamDrawerButton {
                                    id: modeBtn
                                    required property var modelData
                                    width: (modeCol.width - 12) / 3
                                    height: 36
                                    radius: 10
                                    checked: root.duo.mode === modeBtn.modelData.id
                                    fill: checked ? "#38FF3B5C" : "#10FFFFFF"
                                    hoverFill: checked ? "#4DFF3B5C" : "#1EFFFFFF"
                                    edge: checked ? "#AAFF3B5C" : "#1AFFFFFF"
                                    text: modeBtn.modelData.label
                                    onClicked: root.duo.setMode(modeBtn.modelData.id)
                                    Text {
                                        anchors.centerIn: parent
                                        text: modeBtn.modelData.label
                                        color: DesktopTokens.textHigh
                                        font.pixelSize: 12
                                        font.weight: Font.Bold
                                    }
                                }
                            }
                        }

                        Text {
                            width: parent.width
                            text: root.duo.mode === "relay"
                                ? qsTr("Turnos instantáneos: pasas o recuperas el mando cuando quieras.")
                                : root.duo.mode === "copilot"
                                ? qsTr("Copiloto: ambos mandos controlan al mismo tiempo al Jugador 1.")
                                : qsTr("Jugador 2: el invitado entra como Mando 2 para cooperativo local.")
                            color: DesktopTokens.textMuted
                            font.pixelSize: 11
                            wrapMode: Text.WordWrap
                        }

                        // Instant Turn Toggle when in Relay mode & active
                        DesktopStreamDrawerButton {
                            visible: root.duo.active && root.duo.mode === "relay"
                            width: parent.width
                            height: 40
                            radius: 10
                            fill: root.duo.turn === "guest" ? "#3310B981" : "#3338BDF8"
                            hoverFill: root.duo.turn === "guest" ? "#4D10B981" : "#4D38BDF8"
                            edge: root.duo.turn === "guest" ? "#8810B981" : "#8838BDF8"
                            text: root.duo.turn === "guest" ? qsTr("Recuperar mando ahora") : qsTr("Ceder mando al invitado")
                            onClicked: root.duo.toggleTurn()
                            Text {
                                anchors.centerIn: parent
                                text: root.duo.turn === "guest"
                                    ? qsTr("Recuperar mando ahora")
                                    : qsTr("Ceder mando a %1").arg(root.duo.guestName || qsTr("Invitado"))
                                color: "#FFFFFF"
                                font.pixelSize: 13
                                font.weight: Font.Bold
                            }
                        }
                    }
                }

                // Collapsible Video & Input Options (clean, no confusing character presets)
                Rectangle {
                    width: parent.width
                    height: advHeader.height + (root.advancedOptionsExpanded ? advBody.implicitHeight + 14 : 0)
                    radius: 14
                    color: "#10FFFFFF"
                    border.color: "#1BFFFFFF"

                    Item {
                        id: advHeader
                        width: parent.width
                        height: 40
                        Text {
                            anchors.left: parent.left
                            anchors.leftMargin: 12
                            anchors.right: advArrow.left
                            anchors.rightMargin: 8
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTr("Opciones de video y teclado")
                            color: DesktopTokens.textHigh
                            font.pixelSize: 12
                            font.weight: Font.Bold
                            elide: Text.ElideRight
                        }
                        Text {
                            id: advArrow
                            anchors.right: parent.right
                            anchors.rightMargin: 12
                            anchors.verticalCenter: parent.verticalCenter
                            text: root.advancedOptionsExpanded ? "▴" : "▾"
                            color: DesktopTokens.textMuted
                            font.pixelSize: 13
                        }
                        MouseArea {
                            anchors.fill: parent
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.advancedOptionsExpanded = !root.advancedOptionsExpanded
                        }
                    }

                    Column {
                        id: advBody
                        visible: root.advancedOptionsExpanded
                        anchors.top: advHeader.bottom
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.margins: 11
                        anchors.topMargin: 2
                        spacing: 10

                        Row {
                            width: parent.width
                            Column {
                                width: parent.width - 54
                                spacing: 2
                                Text {
                                    text: qsTr("Transmitir video por Valkyr Duo")
                                    color: DesktopTokens.textHigh
                                    font.pixelSize: 12
                                    font.weight: Font.Bold
                                }
                                Text {
                                    text: root.duo.videoMode === "webrtc"
                                        ? qsTr("Video y audio en vivo (desactívalo para Solo Mando con Discord)")
                                        : qsTr("Modo Solo Mando activo")
                                    color: DesktopTokens.textMuted
                                    font.pixelSize: 11
                                    wrapMode: Text.WordWrap
                                    width: parent.width
                                }
                            }
                            DesktopSettingsToggle {
                                anchors.verticalCenter: parent.verticalCenter
                                checked: root.duo.videoMode === "webrtc"
                                onValueChangedByUser: root.duo.setVideoMode(
                                    root.duo.videoMode === "webrtc" ? "controller_only" : "webrtc")
                            }
                        }

                        Row {
                            width: parent.width
                            Column {
                                width: parent.width - 54
                                spacing: 2
                                Text {
                                    text: qsTr("Permitir teclado y ratón del invitado")
                                    color: DesktopTokens.textHigh
                                    font.pixelSize: 12
                                    font.weight: Font.Bold
                                }
                                Text {
                                    text: qsTr("Alt+F4, Cmd+Q y teclas de sistema siempre están bloqueadas.")
                                    color: DesktopTokens.textMuted
                                    font.pixelSize: 11
                                    wrapMode: Text.WordWrap
                                    width: parent.width
                                }
                            }
                            DesktopSettingsToggle {
                                anchors.verticalCenter: parent.verticalCenter
                                checked: root.duo.allowGuestKbMouse
                                onValueChangedByUser: root.duo.setAllowGuestKbMouse(!root.duo.allowGuestKbMouse)
                            }
                        }
                    }
                }
            }
        }
    }

    Keys.onPressed: event => {
        if (event.key === Qt.Key_Escape || event.key === Qt.Key_Back) {
            root.backRequested()
            event.accepted = true
        }
    }
}
