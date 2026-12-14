pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import OpenNOW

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
        transportPath: "lan", mode: "relay", turn: "host", hostChar: "", guestChar: "",
        videoMode: "webrtc", allowGuestKbMouse: false, rttMs: -1, relayUrl: "", lastError: ""
    })
    readonly property var game: ShellStore.selectedGame || ({})
    readonly property string gameTitle: String(game.title || qsTr("Sesión en vivo"))
    property bool useCloudRelay: String(duo.relayUrl || "").length > 0
    property string copiedNotice: ""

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

            Column {
                width: parent.width - 52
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
                        : qsTr("Comparte pantalla y mando en vivo (Mac, PC o Celular)")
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

                // Active Room Card
                Rectangle {
                    visible: root.duo.active
                    width: parent.width
                    height: roomCol.implicitHeight + 24
                    radius: 16
                    color: "#1A8B5CF6"
                    border.color: "#668B5CF6"

                    Column {
                        id: roomCol
                        anchors.fill: parent
                        anchors.margins: 12
                        spacing: 8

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

                        Text {
                            width: parent.width
                            text: root.duo.inviteUrl
                            color: "#93C5FD"
                            font.family: Theme.monoFont
                            font.pixelSize: 11
                            elide: Text.ElideMiddle
                        }

                        Row {
                            width: parent.width
                            spacing: 8
                            DesktopStreamDrawerButton {
                                width: (parent.width - 8) * 0.62
                                height: 36
                                radius: 10
                                fill: "#38FF3B5C"
                                hoverFill: "#55FF3B5C"
                                edge: "#88FF3B5C"
                                text: qsTr("Copiar enlace web")
                                onClicked: root.copyAndFlash(root.duo.inviteUrl, qsTr("¡Enlace copiado! Pásaselo por WhatsApp"))
                                Text {
                                    anchors.centerIn: parent
                                    text: qsTr("🔗 Copiar enlace web")
                                    color: "#FFFFFF"
                                    font.pixelSize: 12
                                    font.weight: Font.Bold
                                }
                            }
                            DesktopStreamDrawerButton {
                                width: (parent.width - 8) * 0.38
                                height: 36
                                radius: 10
                                fill: "#18FFFFFF"
                                hoverFill: "#2AFFFFFF"
                                edge: "#28FFFFFF"
                                text: qsTr("Copiar código")
                                onClicked: root.copyAndFlash(root.duo.roomCode, qsTr("¡Código copiado!"))
                                Text {
                                    anchors.centerIn: parent
                                    text: qsTr("📋 Código")
                                    color: DesktopTokens.textHigh
                                    font.pixelSize: 12
                                    font.weight: Font.Bold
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

                        Text {
                            text: qsTr("Conexión de sala")
                            color: DesktopTokens.textHigh
                            font.pixelSize: 13
                            font.weight: Font.Bold
                        }

                        Row {
                            width: parent.width
                            spacing: 8
                            DesktopStreamDrawerButton {
                                width: (parent.width - 8) / 2
                                height: 38
                                radius: 10
                                checked: root.useCloudRelay
                                fill: checked ? "#338B5CF6" : "#10FFFFFF"
                                hoverFill: checked ? "#448B5CF6" : "#1DFFFFFF"
                                edge: checked ? "#888B5CF6" : "#1CFFFFFF"
                                text: qsTr("Nube (Casas distintas)")
                                onClicked: root.useCloudRelay = true
                                Text {
                                    anchors.centerIn: parent
                                    text: qsTr("☁️ Nube (Internet)")
                                    color: DesktopTokens.textHigh
                                    font.pixelSize: 12
                                    font.weight: Font.Bold
                                }
                            }
                            DesktopStreamDrawerButton {
                                width: (parent.width - 8) / 2
                                height: 38
                                radius: 10
                                checked: !root.useCloudRelay
                                fill: checked ? "#3338BDF8" : "#10FFFFFF"
                                hoverFill: checked ? "#4438BDF8" : "#1DFFFFFF"
                                edge: checked ? "#8838BDF8" : "#1CFFFFFF"
                                text: qsTr("Local / Tailscale")
                                onClicked: root.useCloudRelay = false
                                Text {
                                    anchors.centerIn: parent
                                    text: qsTr("🏠 LAN / Tailscale")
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
                                text: qsTr("URL del servidor Valkyr Duo Relay (Cloudflare Workers)")
                                color: DesktopTokens.textMuted
                                font.pixelSize: 11
                            }
                            TextField {
                                id: relayField
                                width: parent.width
                                height: 38
                                text: root.duo.relayUrl
                                placeholderText: "https://valkyr-duo-relay.tu-cuenta.workers.dev"
                                color: DesktopTokens.textHigh
                                placeholderTextColor: DesktopTokens.textMuted
                                font.pixelSize: 12
                                background: Rectangle {
                                    radius: 10
                                    color: "#16090B11"
                                    border.color: relayField.activeFocus ? "#FF3B5C" : "#24FFFFFF"
                                }
                                onEditingFinished: root.duo.setRelayUrl(text)
                                onTextEdited: root.duo.setRelayUrl(text)
                            }
                        }

                        DesktopStreamDrawerButton {
                            width: parent.width
                            height: 44
                            radius: 12
                            fill: "#DDFF3B5C"
                            hoverFill: "#FFFF4D6B"
                            edge: "#55FFFFFF"
                            text: qsTr("Crear sala Valkyr Duo")
                            onClicked: root.duo.startHost(root.gameTitle, root.useCloudRelay)
                            Text {
                                anchors.centerIn: parent
                                text: qsTr("💜 Crear sala Valkyr Duo")
                                color: "#FFFFFF"
                                font.pixelSize: 14
                                font.weight: Font.Bold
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
                                    { id: "relay", label: "🔄 Relevo" },
                                    { id: "copilot", label: "🤝 Copiloto" },
                                    { id: "player2", label: "🎮 Jugador 2" }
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
                                        font.pixelSize: 11
                                        font.weight: Font.Bold
                                    }
                                }
                            }
                        }

                        Text {
                            width: parent.width
                            text: root.duo.mode === "relay"
                                ? qsTr("Turnos 0 ms: ideal para Resident Evil 2 o Detroit: Become Human.")
                                : root.duo.mode === "copilot"
                                ? qsTr("Copiloto: ambos mandos fusionados en Jugador 1 al mismo tiempo.")
                                : qsTr("Jugador 2: tu pareja entra como Mando 2 para co-op local (It Takes Two).")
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
                                    ? qsTr("🎮 Recuperar el mando ahora")
                                    : qsTr("🔄 Ceder el mando a %1").arg(root.duo.guestChar || root.duo.guestName || qsTr("Invitado"))
                                color: "#FFFFFF"
                                font.pixelSize: 13
                                font.weight: Font.Bold
                            }
                        }
                    }
                }

                // Character Turn Tags (Detroit / RE2 / It Takes Two)
                Rectangle {
                    width: parent.width
                    height: charCol.implicitHeight + 22
                    radius: 14
                    color: "#10FFFFFF"
                    border.color: "#1BFFFFFF"

                    Column {
                        id: charCol
                        anchors.fill: parent
                        anchors.margins: 11
                        spacing: 8

                        Text {
                            text: qsTr("Etiquetas de personaje")
                            color: DesktopTokens.textHigh
                            font.pixelSize: 13
                            font.weight: Font.Bold
                        }

                        Row {
                            width: parent.width
                            spacing: 6
                            Repeater {
                                model: [
                                    { label: "Connor / Kara", h: "Connor", g: "Kara" },
                                    { label: "Leon / Claire", h: "Leon", g: "Claire" },
                                    { label: "Cody / May", h: "Cody", g: "May" }
                                ]
                                delegate: DesktopStreamDrawerButton {
                                    id: charPresetBtn
                                    required property var modelData
                                    width: (charCol.width - 12) / 3
                                    height: 30
                                    radius: 8
                                    fill: "#14FFFFFF"
                                    hoverFill: "#26FFFFFF"
                                    edge: "#1EFFFFFF"
                                    text: charPresetBtn.modelData.label
                                    onClicked: {
                                        hostCharField.text = charPresetBtn.modelData.h
                                        guestCharField.text = charPresetBtn.modelData.g
                                        root.duo.setCharacters(charPresetBtn.modelData.h, charPresetBtn.modelData.g)
                                    }
                                    Text {
                                        anchors.centerIn: parent
                                        text: charPresetBtn.modelData.label
                                        color: DesktopTokens.textHigh
                                        font.pixelSize: 10
                                        font.weight: Font.DemiBold
                                    }
                                }
                            }
                        }

                        Row {
                            width: parent.width
                            spacing: 8
                            TextField {
                                id: hostCharField
                                width: (parent.width - 8) / 2
                                height: 34
                                text: root.duo.hostChar
                                placeholderText: qsTr("Tu personaje")
                                color: DesktopTokens.textHigh
                                placeholderTextColor: DesktopTokens.textMuted
                                font.pixelSize: 12
                                background: Rectangle {
                                    radius: 8; color: "#18090B11"
                                    border.color: hostCharField.activeFocus ? "#FF3B5C" : "#20FFFFFF"
                                }
                                onEditingFinished: root.duo.setCharacters(hostCharField.text, guestCharField.text)
                            }
                            TextField {
                                id: guestCharField
                                width: (parent.width - 8) / 2
                                height: 34
                                text: root.duo.guestChar
                                placeholderText: qsTr("Su personaje")
                                color: DesktopTokens.textHigh
                                placeholderTextColor: DesktopTokens.textMuted
                                font.pixelSize: 12
                                background: Rectangle {
                                    radius: 8; color: "#18090B11"
                                    border.color: guestCharField.activeFocus ? "#38BDF8" : "#20FFFFFF"
                                }
                                onEditingFinished: root.duo.setCharacters(hostCharField.text, guestCharField.text)
                            }
                        }
                    }
                }

                // Video & Safety Options
                Rectangle {
                    width: parent.width
                    height: optCol.implicitHeight + 22
                    radius: 14
                    color: "#10FFFFFF"
                    border.color: "#1BFFFFFF"

                    Column {
                        id: optCol
                        anchors.fill: parent
                        anchors.margins: 11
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
                                        ? qsTr("Video + audio en vivo (desactívalo para Solo Mando con Discord)")
                                        : qsTr("Modo Solo Mando activo (ultra ligero)")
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
