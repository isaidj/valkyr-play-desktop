pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import OpenNOW
import "DuoAvatarCatalog.js" as Catalog
import "DuoMenuNav.js" as Nav

// Valkyr Duo page of the in-stream menu (Ctrl+G › Valkyr Duo). Every action of the session
// lives here instead of on top of the game; arrows / D-pad move, Enter / A selects, Esc / B back.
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
        videoMode: "webrtc", allowGuestKbMouse: false, rttMs: -1, relayUrl: "", lastError: "",
        pendingRequestMessage: "", laserMode: false
    })
    readonly property var game: ShellStore.selectedGame || ({})
    readonly property string gameTitle: String(game.title || qsTr("Sesión en vivo"))
    readonly property bool hasRelay: String(duo.relayUrl || "").length > 0
    readonly property bool requestPending: String(duo.pendingRequestMessage || "").length > 0
    readonly property bool relayTurns: Boolean(duo.active && duo.guestConnected && duo.mode === "relay")
    readonly property string guestLabel: duo.guestName || qsTr("Invitado")
    property bool useCloudRelay: hasRelay
    property string copiedNotice: ""

    Component.onCompleted: {
        if (root.duo.setMyAvatar && !root.duo.myAvatar)
            root.duo.setMyAvatar(Catalog.randomId())
        navItems.forEach(item => item.activeFocusChanged.connect(() => {
            if (item.activeFocus) scroller.reveal(item)
        }))
    }

    DuoAvatarPicker {
        id: hostAvatarPicker
        parent: Overlay.overlay
        selectedId: root.duo.myAvatar || ""
        onPicked: (id) => { if (root.duo.setMyAvatar) root.duo.setMyAvatar(id) }
        onClosed: avatarButton.forceActiveFocus()
    }

    Timer {
        id: copiedTimer
        interval: 2200
        onTriggered: root.copiedNotice = ""
    }

    // Focus order; side-by-side buttons share a navRow.
    readonly property var navItems: [backBtn, acceptRequestRow, declineRequestRow, turnRow, passStreamRow, diceRow, laserRow,
        avatarButton, hostNameField, createRow, internetButton, lanButton, relayField,
        relayModeButton, copilotModeButton, player2ModeButton,
        copyInviteRow, copyLinkRow, copyCodeRow, videoRow, autoRow, kbmRow, closeRoomRow]

    function focusFirst() {
        const target = root.requestPending ? acceptRequestRow
            : root.relayTurns ? turnRow
            : !root.duo.active ? createRow : backBtn
        target.forceActiveFocus()
        scroller.reveal(target)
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

    // Entering the page while the guest asks for the controls goes straight to the answer.
    onRequestPendingChanged: if (requestPending && active) Qt.callLater(focusFirst)

    component SectionLabel: Text {
        width: parent ? parent.width : 0
        topPadding: 6
        color: DesktopTokens.textFaint
        font.family: DesktopTokens.monoFont
        font.pixelSize: 9
        font.weight: Font.Bold
        font.letterSpacing: 1.1
    }

    component ChoiceButton: DesktopStreamDrawerButton {
        id: choice
        property string label: ""
        property string navRow: ""
        height: 38
        radius: 10
        text: label
        fill: checked ? Qt.rgba(Theme.focus.r, Theme.focus.g, Theme.focus.b, Theme.lightMode ? 0.14 : 0.18) : DesktopTokens.raised
        hoverFill: checked ? Qt.rgba(Theme.focus.r, Theme.focus.g, Theme.focus.b, Theme.lightMode ? 0.22 : 0.28) : DesktopTokens.raisedStrong
        edge: checked ? Qt.rgba(Theme.focus.r, Theme.focus.g, Theme.focus.b, 0.6) : DesktopTokens.seamSoft
        Accessible.checkable: true
        Accessible.checked: checked
        Text {
            anchors.centerIn: parent
            text: choice.label
            color: DesktopTokens.textHigh
            font.family: DesktopTokens.bodyFont
            font.pixelSize: 12
            font.weight: choice.checked ? Font.Bold : Font.DemiBold
        }
    }

    // Header
    Item {
        id: header
        x: 20; y: 20
        width: parent.width - 40
        height: 44

        DesktopStreamDrawerButton {
            id: backBtn
            width: 38; height: 38
            anchors.verticalCenter: parent.verticalCenter
            radius: 10
            text: qsTr("Volver")
            onClicked: root.backRequested()
            Text {
                anchors.centerIn: parent
                text: "‹"
                color: DesktopTokens.textHigh
                font.family: DesktopTokens.bodyFont
                font.pixelSize: 22
                font.weight: Font.Bold
            }
        }
        // The pair at a glance: you and your guest, the one who plays now in front with a ring
        // in the theme accent.
        Item {
            id: guestFace
            visible: root.duo.active && root.duo.guestConnected
            x: backBtn.width + 12
            width: visible ? 62 : 0
            height: 38
            anchors.verticalCenter: parent.verticalCenter
            readonly property bool guestPlays: root.relayTurns && root.duo.turn === "guest"
            DuoAvatar {
                x: guestFace.guestPlays ? 0 : 24
                z: guestFace.guestPlays ? 0 : 1
                width: 38; height: 38
                avatarId: root.duo.myAvatar || ""
                fallbackName: root.duo.hostName || "A"
                ringColor: guestFace.guestPlays || !root.relayTurns ? DesktopTokens.seam : Theme.focus
                Behavior on x { NumberAnimation { duration: DesktopTokens.motionDuration; easing.type: Easing.OutCubic } }
            }
            DuoAvatar {
                x: guestFace.guestPlays ? 24 : 0
                z: guestFace.guestPlays ? 1 : 0
                width: 38; height: 38
                avatarId: root.duo.guestAvatar || ""
                fallbackName: root.guestLabel
                ringColor: guestFace.guestPlays ? Theme.focus : DesktopTokens.seam
                Behavior on x { NumberAnimation { duration: DesktopTokens.motionDuration; easing.type: Easing.OutCubic } }
            }
        }
        Column {
            x: backBtn.width + 12 + (guestFace.visible ? guestFace.width + 12 : 0)
            width: parent.width - x
            anchors.verticalCenter: parent.verticalCenter
            spacing: 2
            Text {
                text: "Valkyr Duo"
                color: DesktopTokens.textHigh
                font.family: DesktopTokens.displayFont
                font.pixelSize: 18
                font.weight: Font.Black
            }
            Text {
                width: parent.width
                text: root.duo.active
                    ? (root.duo.guestConnected
                        ? qsTr("Con %1 · %2").arg(root.guestLabel).arg(root.duo.rttMs > 0 ? root.duo.rttMs + " ms" : String(root.duo.transportPath).toUpperCase())
                        : qsTr("Sala %1 · esperando invitado").arg(root.duo.roomCode))
                    : qsTr("Juega en pareja con código o QR")
                color: DesktopTokens.textMuted
                font.family: DesktopTokens.bodyFont
                font.pixelSize: 12
                elide: Text.ElideRight
            }
        }
    }

    Flickable {
        id: scroller
        x: 20
        y: header.y + header.height + 14
        width: parent.width - 40
        height: footer.y - y - 10
        contentWidth: width
        contentHeight: contentCol.implicitHeight + 12
        interactive: contentHeight > height
        boundsBehavior: Flickable.StopAtBounds
        clip: true

        function reveal(item) {
            if (!item || !item.visible) return
            const p = item.mapToItem(contentCol, 0, 0)
            if (p.y < 0 || p.y > contentCol.height) return
            const top = p.y - 8
            const bottom = p.y + item.height + 12
            if (top < contentY) contentY = Math.max(0, top)
            else if (bottom > contentY + height) contentY = Math.min(Math.max(0, contentHeight - height), bottom - height)
        }

        Column {
            id: contentCol
            width: scroller.width
            spacing: 10

            // The guest asked for the controls.
            Rectangle {
                objectName: "duoControlRequestCard"
                visible: root.requestPending
                width: parent.width
                height: requestCol.implicitHeight + 24
                radius: 14
                color: Qt.rgba(Theme.focus.r, Theme.focus.g, Theme.focus.b, Theme.lightMode ? 0.08 : 0.10)
                border.width: 1
                border.color: Qt.rgba(Theme.focus.r, Theme.focus.g, Theme.focus.b, 0.45)
                Column {
                    id: requestCol
                    x: 12; y: 12
                    width: parent.width - 24
                    spacing: 10
                    Text {
                        width: parent.width
                        text: root.duo.pendingRequestMessage || ""
                        color: DesktopTokens.textHigh
                        font.family: DesktopTokens.bodyFont
                        font.pixelSize: 13
                        font.weight: Font.Bold
                        wrapMode: Text.WordWrap
                    }
                    Row {
                        width: parent.width
                        spacing: 8
                        DuoMenuRow {
                            id: acceptRequestRow
                            width: (parent.width - 8) / 2
                            navRow: "request"
                            tone: "accent"
                            glyph: "swap"
                            title: qsTr("Ceder mando")
                            onClicked: root.duo.respondControlRequest(true)
                        }
                        DuoMenuRow {
                            id: declineRequestRow
                            width: (parent.width - 8) / 2
                            navRow: "request"
                            title: qsTr("Ahora no")
                            onClicked: root.duo.respondControlRequest(false)
                        }
                    }
                }
            }

            Rectangle {
                visible: String(root.duo.lastError || "").length > 0
                width: parent.width
                height: errText.implicitHeight + 18
                radius: 12
                color: Theme.lightMode ? "#14B42318" : "#1FFF8A80"
                border.width: 1
                border.color: Theme.lightMode ? "#66B42318" : "#52FF8A80"
                Text {
                    id: errText
                    anchors.fill: parent
                    anchors.margins: 9
                    text: root.duo.lastError || ""
                    color: Theme.lightMode ? "#9F1239" : "#FFB4AE"
                    font.family: DesktopTokens.bodyFont
                    font.pixelSize: 12
                    wrapMode: Text.WordWrap
                }
            }

            // ---- In the session: turns, dice, laser ----
            SectionLabel { visible: root.duo.active && root.duo.guestConnected; text: qsTr("PARTIDA") }
            DuoMenuRow {
                id: turnRow
                objectName: "duoTurnRow"
                visible: root.relayTurns
                tone: "accent"
                glyph: "swap"
                title: root.duo.turn === "guest" ? qsTr("Recuperar el mando") : qsTr("Ceder el mando a %1").arg(root.guestLabel)
                subtitle: root.duo.turn === "guest" ? qsTr("Ahora juega %1").arg(root.guestLabel) : qsTr("Ahora juegas tú")
                shortcutText: "Ctrl+Shift+R"
                onClicked: root.duo.toggleTurn()
            }
            DuoMenuRow {
                id: passStreamRow
                objectName: "duoPassStreamRow"
                // The other computer runs the app with the same GeForce NOW account signed in.
                visible: Boolean(root.duo.active && root.duo.guestConnected && root.duo.peerCanHoldStream)
                enabled: ShellStore.duoHandoff.canPass
                glyph: "video"
                title: root.duo.streamOwner
                    ? qsTr("Pasar la transmisión original a %1").arg(root.guestLabel)
                    : qsTr("Devolver la transmisión original a %1").arg(root.guestLabel)
                subtitle: ShellStore.duoHandoff.busy ? qsTr("Cambiando…")
                    : root.duo.streamOwner
                        ? qsTr("Recibe NVIDIA directo; tú sigues de anfitrión y te llega su retransmisión")
                        : qsTr("La partida vuelve a su equipo; tú vuelves a ver su retransmisión")
                onClicked: {
                    if (ShellStore.duoHandoff.pass())
                        root.resumeRequested()
                }
            }
            DuoMenuRow {
                id: diceRow
                visible: Boolean(root.duo.active && root.duo.guestConnected)
                glyph: "dice"
                title: qsTr("Dados")
                subtitle: qsTr("Decidan a la suerte quién juega")
                onClicked: {
                    root.duo.openDice()
                    root.resumeRequested()
                }
            }
            DuoMenuRow {
                id: laserRow
                visible: Boolean(root.duo.active && root.duo.guestConnected)
                glyph: "laser"
                title: qsTr("Láser")
                subtitle: qsTr("Señala un punto de la pantalla con un clic")
                switchVisible: true
                switchOn: Boolean(root.duo.laserMode)
                onClicked: root.duo.toggleLaserMode()
            }

            // ---- Before the room: who you are and how to connect ----
            SectionLabel { visible: !root.duo.active; text: qsTr("TU PERFIL") }
            Row {
                objectName: "duoHostProfileRow"
                visible: !root.duo.active
                width: parent.width
                spacing: 10
                DesktopStreamDrawerButton {
                    id: avatarButton
                    width: 48; height: 48
                    radius: 24
                    text: qsTr("Elegir tu foto de perfil")
                    fill: "transparent"; hoverFill: "transparent"; edge: "transparent"
                    onClicked: hostAvatarPicker.open()
                    DuoAvatar {
                        anchors.fill: parent
                        avatarId: root.duo.myAvatar || ""
                        fallbackName: hostNameField.text
                        ringColor: avatarButton.hovered || avatarButton.activeFocus ? Theme.focus : DesktopTokens.seam
                    }
                }
                TextField {
                    id: hostNameField
                    width: parent.width - 58
                    height: 40
                    anchors.verticalCenter: parent.verticalCenter
                    maximumLength: 24
                    text: root.duo.hostName === "Anfitrión" ? "" : (root.duo.hostName || "")
                    placeholderText: qsTr("Tu nombre (lo verá tu invitado)")
                    color: DesktopTokens.textHigh
                    placeholderTextColor: DesktopTokens.textMuted
                    font.family: DesktopTokens.bodyFont
                    font.pixelSize: 13
                    selectByMouse: true
                    background: Rectangle {
                        radius: 10
                        color: DesktopTokens.raised
                        border.width: hostNameField.activeFocus ? 2 : 1
                        border.color: hostNameField.activeFocus ? Theme.focus : DesktopTokens.seam
                    }
                    onTextEdited: if (root.duo.setHostName) root.duo.setHostName(text)
                    Keys.onReturnPressed: createRow.forceActiveFocus()
                }
            }
            DuoMenuRow {
                id: createRow
                objectName: "duoCreateRoomRow"
                visible: !root.duo.active
                tone: "accent"
                glyph: "desktop-coop.svg"
                title: qsTr("Crear sala")
                subtitle: root.useCloudRelay && root.hasRelay ? qsTr("Por internet · casas distintas") : qsTr("Red local o Tailscale")
                onClicked: root.duo.startHost(root.gameTitle, root.useCloudRelay && root.hasRelay)
            }
            SectionLabel { visible: !root.duo.active; text: qsTr("CONEXIÓN") }
            Row {
                visible: !root.duo.active
                width: parent.width
                spacing: 8
                ChoiceButton {
                    id: internetButton
                    width: (parent.width - 8) / 2
                    navRow: "network"
                    label: qsTr("Internet")
                    checked: root.useCloudRelay
                    onClicked: root.useCloudRelay = true
                }
                ChoiceButton {
                    id: lanButton
                    width: (parent.width - 8) / 2
                    navRow: "network"
                    label: qsTr("Red local")
                    checked: !root.useCloudRelay
                    onClicked: root.useCloudRelay = false
                }
            }
            TextField {
                id: relayField
                visible: !root.duo.active && root.useCloudRelay
                width: parent.width
                height: 38
                text: root.duo.relayUrl || ""
                placeholderText: "https://valkyr-duo-relay.tu-cuenta.workers.dev"
                color: DesktopTokens.textHigh
                placeholderTextColor: DesktopTokens.textMuted
                font.family: DesktopTokens.bodyFont
                font.pixelSize: 12
                selectByMouse: true
                background: Rectangle {
                    radius: 10
                    color: DesktopTokens.raised
                    border.width: relayField.activeFocus ? 2 : 1
                    border.color: relayField.activeFocus ? Theme.focus : DesktopTokens.seam
                }
                onEditingFinished: root.duo.setRelayUrl(text)
                onTextEdited: root.duo.setRelayUrl(text)
            }
            Text {
                visible: !root.duo.active && root.useCloudRelay && !root.hasRelay
                width: parent.width
                text: qsTr("Pega aquí el servidor de sala; se guarda una sola vez.")
                color: DesktopTokens.textMuted
                font.family: DesktopTokens.bodyFont
                font.pixelSize: 11
                wrapMode: Text.WordWrap
            }

            // ---- Control mode ----
            SectionLabel { text: qsTr("MODO DE CONTROL") }
            Row {
                width: parent.width
                spacing: 6
                ChoiceButton {
                    id: relayModeButton
                    width: (parent.width - 12) / 3
                    navRow: "mode"
                    label: qsTr("Relevo")
                    checked: root.duo.mode === "relay"
                    onClicked: root.duo.setMode("relay")
                }
                ChoiceButton {
                    id: copilotModeButton
                    width: (parent.width - 12) / 3
                    navRow: "mode"
                    label: qsTr("Copiloto")
                    checked: root.duo.mode === "copilot"
                    onClicked: root.duo.setMode("copilot")
                }
                ChoiceButton {
                    id: player2ModeButton
                    width: (parent.width - 12) / 3
                    navRow: "mode"
                    label: qsTr("Jugador 2")
                    checked: root.duo.mode === "player2"
                    onClicked: root.duo.setMode("player2")
                }
            }
            Text {
                width: parent.width
                text: root.duo.mode === "relay"
                    ? qsTr("Por turnos: uno juega y el otro mira; se pasan el mando cuando quieran.")
                    : root.duo.mode === "copilot"
                    ? qsTr("Los dos mandos controlan al mismo jugador a la vez.")
                    : qsTr("El invitado entra como mando 2 para cooperativo local.")
                color: DesktopTokens.textMuted
                font.family: DesktopTokens.bodyFont
                font.pixelSize: 11
                wrapMode: Text.WordWrap
            }

            // ---- Invite (open room) ----
            SectionLabel { visible: root.duo.active; text: qsTr("INVITAR") }
            Rectangle {
                visible: root.duo.active
                width: parent.width
                height: inviteCol.implicitHeight + 24
                radius: 14
                color: DesktopTokens.raised
                border.width: 1
                border.color: DesktopTokens.seamSoft
                Column {
                    id: inviteCol
                    x: 12; y: 12
                    width: parent.width - 24
                    spacing: 10
                    Row {
                        width: parent.width
                        spacing: 12
                        Rectangle {
                            id: qrBox
                            visible: Boolean(root.duo.qrRows && root.duo.qrRows.length > 0)
                            width: visible ? 112 : 0
                            height: 112
                            radius: 10
                            color: "#FFFFFF"
                            Canvas {
                                id: qrCanvas
                                anchors.fill: parent
                                anchors.margins: 8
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
                                            if (line.charAt(x) === "1")
                                                ctx.fillRect(Math.floor(x * cell), Math.floor(y * cell), Math.ceil(cell), Math.ceil(cell))
                                        }
                                    }
                                }
                            }
                        }
                        Column {
                            width: parent.width - qrBox.width - (qrBox.visible ? 12 : 0)
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 4
                            Text {
                                text: qsTr("CÓDIGO")
                                color: DesktopTokens.textFaint
                                font.family: DesktopTokens.monoFont
                                font.pixelSize: 9
                                font.weight: Font.Bold
                                font.letterSpacing: 1.1
                            }
                            Text {
                                text: root.duo.roomCode || ""
                                color: DesktopTokens.textHigh
                                font.family: DesktopTokens.monoFont
                                font.pixelSize: 26
                                font.weight: Font.Bold
                                font.letterSpacing: 4
                            }
                            Text {
                                width: parent.width
                                visible: qrBox.visible
                                text: qsTr("Escanéalo con el celular para entrar sin escribir.")
                                color: DesktopTokens.textMuted
                                font.family: DesktopTokens.bodyFont
                                font.pixelSize: 11
                                wrapMode: Text.WordWrap
                            }
                        }
                    }
                    DuoMenuRow {
                        id: copyInviteRow
                        tone: root.duo.guestConnected ? "" : "accent"
                        glyph: "copy"
                        title: qsTr("Copiar invitación")
                        subtitle: qsTr("Para WhatsApp o Discord")
                        onClicked: root.copyAndFlash(root.buildWhatsAppInvite(), qsTr("Invitación copiada"))
                    }
                    Row {
                        width: parent.width
                        spacing: 8
                        DuoMenuRow {
                            id: copyLinkRow
                            width: (parent.width - 8) / 2
                            navRow: "copy"
                            glyph: "link"
                            title: qsTr("Enlace")
                            onClicked: root.copyAndFlash(root.duo.inviteUrl, qsTr("Enlace copiado"))
                        }
                        DuoMenuRow {
                            id: copyCodeRow
                            width: (parent.width - 8) / 2
                            navRow: "copy"
                            glyph: "copy"
                            title: qsTr("Código")
                            onClicked: root.copyAndFlash(root.duo.roomCode, qsTr("Código copiado"))
                        }
                    }
                    Text {
                        visible: root.copiedNotice.length > 0
                        text: "✓ " + root.copiedNotice
                        color: Theme.lightMode ? DesktopTokens.flightReady : DesktopTokens.mint
                        font.family: DesktopTokens.bodyFont
                        font.pixelSize: 11
                        font.weight: Font.DemiBold
                    }
                }
            }

            // ---- What the guest receives ----
            SectionLabel { text: qsTr("INVITADO") }
            DuoMenuRow {
                id: videoRow
                glyph: "video"
                title: qsTr("Enviar video y audio")
                subtitle: root.duo.videoMode === "webrtc" ? qsTr("Apágalo si el invitado mira por Discord") : qsTr("Modo solo mando")
                switchVisible: true
                switchOn: root.duo.videoMode === "webrtc"
                onClicked: root.duo.setVideoMode(root.duo.videoMode === "webrtc" ? "controller_only" : "webrtc")
            }
            DuoMenuRow {
                id: autoRow
                visible: Qt.platform.os === "osx" && root.duo.active && root.duo.videoMode === "webrtc"
                readonly property var info: root.duo.quality || ({})
                glyph: "video"
                switchVisible: true
                switchOn: Boolean(info.enabled)
                title: switchOn ? qsTr("Invitado · Auto experimental") : qsTr("Invitado · Original")
                subtitle: {
                    if (info.state === "fallback") return qsTr("Original · codificador o formato no disponible")
                    if (info.state === "returning") return qsTr("Volviendo al original…")
                    if (!switchOn) return qsTr("Auto adapta solo la copia del invitado")
                    if (info.state === "adapted") return qsTr("H.264 · objetivo %1 Mbps").arg((Number(info.kbps) / 1000).toFixed(1))
                    if (info.state === "warming") return qsTr("Preparando VideoToolbox…")
                    if (info.state === "waiting") return qsTr("Original · esperando datos compatibles")
                    return qsTr("Original · vigilando la red")
                }
                onClicked: root.duo.setAdaptive(!switchOn)
            }
            DuoMenuRow {
                id: kbmRow
                glyph: "keyboard"
                title: qsTr("Teclado y ratón del invitado")
                subtitle: qsTr("Alt+F4, Cmd+Q y teclas del sistema siempre bloqueadas")
                switchVisible: true
                switchOn: Boolean(root.duo.allowGuestKbMouse)
                onClicked: root.duo.setAllowGuestKbMouse(!root.duo.allowGuestKbMouse)
            }

            Item { width: 1; height: 4; visible: root.duo.active }
            DuoMenuRow {
                id: closeRoomRow
                visible: root.duo.active
                tone: "danger"
                glyph: "desktop-close.svg"
                title: qsTr("Cerrar sala")
                subtitle: root.duo.guestConnected ? qsTr("%1 saldrá de la partida").arg(root.guestLabel) : ""
                onClicked: root.duo.stopHost()
            }
        }
    }

    Row {
        id: footer
        x: 20
        y: parent.height - height - 18
        spacing: 16
        DesktopKeyHint { visible: !root.controllerHints; keyText: "↑ ↓"; shortcut: "Up+Down"; label: qsTr("Move"); compact: true }
        DesktopKeyHint { visible: !root.controllerHints; keyText: "Enter"; label: qsTr("Select"); compact: true }
        DesktopKeyHint { visible: !root.controllerHints; keyText: "Esc"; label: qsTr("Back"); compact: true }
        ControllerGlyph { visible: root.controllerHints; glyph: "A"; label: qsTr("Select"); glyphSize: 18; labelPixelSize: 11; labelWeight: Font.DemiBold; glyphColor: DesktopTokens.mint }
        ControllerGlyph { visible: root.controllerHints; glyph: "B"; label: qsTr("Back"); glyphSize: 18; labelPixelSize: 11; labelWeight: Font.DemiBold; glyphColor: DesktopTokens.danger }
    }

    Keys.onPressed: event => {
        let target = null
        if (event.key === Qt.Key_Escape || event.key === Qt.Key_Back) {
            // Esc inside a text field just leaves the field.
            if (hostNameField.activeFocus || relayField.activeFocus) {
                (hostNameField.activeFocus ? createRow : internetButton).forceActiveFocus()
            } else {
                root.backRequested()
            }
            event.accepted = true
            return
        }
        if (event.key === Qt.Key_Up) target = Nav.next(root.navItems, "up")
        else if (event.key === Qt.Key_Down) target = Nav.next(root.navItems, "down")
        else if (event.key === Qt.Key_Left && !hostNameField.activeFocus && !relayField.activeFocus) target = Nav.next(root.navItems, "left")
        else if (event.key === Qt.Key_Right && !hostNameField.activeFocus && !relayField.activeFocus) target = Nav.next(root.navItems, "right")
        else if (event.key === Qt.Key_PageDown) { scroller.contentY = Math.min(Math.max(0, scroller.contentHeight - scroller.height), scroller.contentY + scroller.height * 0.8); event.accepted = true; return }
        else if (event.key === Qt.Key_PageUp) { scroller.contentY = Math.max(0, scroller.contentY - scroller.height * 0.8); event.accepted = true; return }
        else return
        if (target) target.forceActiveFocus()
        event.accepted = true
    }
}
