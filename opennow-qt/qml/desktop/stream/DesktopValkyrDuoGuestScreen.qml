pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Window
import OpenNOW
import "DuoAvatarCatalog.js" as Catalog
import "DuoMenuNav.js" as Nav

FocusScope {
    id: root
    objectName: "desktopValkyrDuoGuestScreen"
    readonly property var duo: typeof ValkyrDuo !== "undefined" ? ValkyrDuo : null
    readonly property bool inSession: Boolean(duo && (duo.guestActive || duo.guestConnecting))
    // Leaving mid-game asks first; see the confirmation card at the end of this file.
    property bool confirmLeave: false
    visible: Boolean(duo && duo.guestScreenOpen)
    focus: visible

    property bool showOptions: false

    // ---- Keyboard & mouse in the session (like a normal stream) ----
    // Ctrl+G opens the Duo menu (and frees the mouse), F8 frees/locks the mouse, Ctrl+N shows stats.
    property bool showMenu: false
    property bool showStats: false
    readonly property var health: duo ? duo.guestHealth || ({}) : ({})
    property var pendingCursor: null
    property bool pointerLockWanted: true
    readonly property bool kbmAllowed: Boolean(duo && duo.guestAllowKbMouse)
    readonly property bool overlayOpen: showMenu || confirmLeave
    readonly property string shortcutPointer: String(ShellStore.settings.shortcutTogglePointerLock ?? "F8")
    readonly property string shortcutStats: String(ShellStore.settings.shortcutToggleStats ?? "Ctrl+N")
    readonly property string shortcutMenu: "Ctrl+G"

    readonly property bool relayTurns: Boolean(duo && duo.guestHostConnected && duo.guestMode === "relay")
    readonly property string turnKey: !relayTurns ? "" : (duo.guestCanControl ? "guest" : "host")
    readonly property string hostLabel: duo ? (duo.guestHostName || qsTr("Anfitrión")) : ""
    readonly property color mineColor: Theme.mediaAccent
    readonly property color theirsColor: "#E6EAF5"
    readonly property string statusLine: {
        if (!duo) return ""
        if (!duo.guestHostConnected) return qsTr("Sala %1 · esperando al anfitrión").arg(duo.guestRoomCode)
        const ping = duo.guestRttMs > 0 ? " · " + duo.guestRttMs + " ms" : ""
        if (duo.guestMode === "copilot") return qsTr("Copiloto con %1").arg(hostLabel) + ping
        if (duo.guestMode === "player2") return qsTr("Jugador 2 con %1").arg(hostLabel) + ping
        return (duo.guestCanControl ? qsTr("Juegas tú") : qsTr("Juega %1").arg(duo.guestHostChar || hostLabel)) + ping
    }
    // The gamepad drives this menu like the stream menu (see Main.syncInputOwnership).
    Binding { target: ShellStore; property: "duoGuestMenuOpen"; value: root.inSession && root.overlayOpen }

    function keyLabel(sequence) {
        return Qt.platform.os === "osx" ? String(sequence).replace("Ctrl+", "⌘").replace("Shift+", "⇧") : String(sequence)
    }
    function closeMenu() {
        root.showMenu = false
        Qt.callLater(root.restoreVideoFocus)
    }
    // Relay turns: ask for the controls, or give them back right away ("¡Sálvame!").
    function turnAction() {
        if (!root.duo || !root.relayTurns) return
        if (root.duo.guestCanControl) root.duo.guestPanicHandoff()
        else if (!root.duo.guestPendingRequest) {
            root.duo.guestRequestControl()
            guestToast.show(qsTr("Pediste el mando"), qsTr("%1 decide").arg(root.hostLabel), root.theirsColor)
        }
    }

    function guestShortcutBindings() {
        return {
            "guide": [root.shortcutMenu],
            "toggle-pointer-lock": [root.shortcutPointer],
            "toggle-stats": [root.shortcutStats],
            "duo-turn": [root.shortcutTurn],
            "request-exit": [String(ShellStore.settings.shortcutStopStream ?? "Ctrl+Shift+Q")]
        }
    }
    readonly property string shortcutTurn: "Ctrl+Shift+R"

    function applyGuestShortcut(action) {
        if (action === "guide") {
            root.confirmLeave = false
            root.showMenu = !root.showMenu
            if (!root.showMenu) Qt.callLater(root.restoreVideoFocus)
        } else if (action === "toggle-stats") {
            root.showStats = !root.showStats
        } else if (action === "duo-turn") {
            root.turnAction()
        } else if (action === "toggle-pointer-lock") {
            if (Qt.platform.os === "osx") {
                root.pointerLockWanted = !root.pointerLockWanted
            } else if (videoLoader.item) {
                videoLoader.item.togglePointerLock()
            }
            Qt.callLater(root.restoreVideoFocus)
        } else if (action === "request-exit") {
            root.showMenu = false
            root.confirmLeave = true
        }
    }

    // Guide (or the session chord) on the controller opens / closes the menu, like a stream.
    Connections {
        target: typeof ControllerInput !== "undefined" ? ControllerInput : null
        ignoreUnknownSignals: true
        function onLocalActionRequested(action) {
            if (root.visible && root.inSession && !root.confirmLeave) root.applyGuestShortcut("guide")
        }
    }

    // When the video surface is not capturing the keyboard (menu open, no keyboard permission,
    // not your turn) these keep the same shortcuts working; while it captures, it handles them.
    readonly property bool videoCapturing: Boolean(videoLoader.item && videoLoader.item.captureActive)
    Shortcut {
        sequences: [root.shortcutMenu]
        enabled: root.inSession && (root.overlayOpen || !root.videoCapturing)
        onActivated: root.applyGuestShortcut("guide")
    }
    Shortcut {
        sequences: [root.shortcutStats]
        enabled: root.inSession && (root.overlayOpen || !root.videoCapturing)
        onActivated: root.applyGuestShortcut("toggle-stats")
    }
    Shortcut {
        sequences: [root.shortcutTurn]
        enabled: root.inSession && !root.videoCapturing
        onActivated: root.applyGuestShortcut("duo-turn")
    }
    // The name is asked up front so the host sees who joined (it used to hide under "Opciones").
    readonly property bool nameReady: guestNickField.text.trim().length > 0

    function tryJoin(code) {
        const trimmed = String(code || "").trim()
        if (!root.duo || trimmed.length === 0)
            return
        if (!root.nameReady) {
            guestNickField.forceActiveFocus()
            return
        }
        root.duo.setGuestNickname(guestNickField.text)
        root.duo.joinGuest(trimmed, root.controllerOnlyChoice)
    }

    Component.onCompleted: {
        if (root.duo && !root.duo.myAvatar)
            root.duo.setMyAvatar(Catalog.randomId())
    }

    DuoAvatarPicker {
        id: guestAvatarPicker
        parent: Overlay.overlay
        selectedId: root.duo ? root.duo.myAvatar : ""
        onPicked: (id) => { if (root.duo) root.duo.setMyAvatar(id) }
    }
    property bool controllerOnlyChoice: false

    ListModel { id: laserPingsModel }

    function restoreVideoFocus() {
        if (videoLoader.item && root.duo && root.duo.guestActive && !root.duo.laserMode) {
            videoLoader.item.forceActiveFocus()
            videoLoader.item.resynchronizeInput()
        }
    }

    onVisibleChanged: {
        if (visible && duo) {
            if (duo.guestInitialCode.length > 0 && codeField.text.trim().length === 0) {
                codeField.text = duo.guestInitialCode
            }
            if (!root.inSession) {
                codeField.forceActiveFocus()
            } else {
                Qt.callLater(root.restoreVideoFocus)
            }
        }
    }

    Connections {
        target: root.duo
        ignoreUnknownSignals: true
        function onLaserPingReceived(x, y, color, label, sender) {
            if (!root.inSession) return
            laserPingsModel.append({
                nx: x,
                ny: y,
                pingColor: color,
                pingLabel: label,
                createdAt: Date.now()
            })
        }
        function onGuestStateChanged() {
            if (!root.duo || !root.duo.guestActive) root.pendingCursor = null
            if (root.visible && root.duo) {
                if (root.duo.guestInitialCode.length > 0 && codeField.text.trim().length === 0) {
                    codeField.text = root.duo.guestInitialCode
                }
                if (root.duo.guestActive) {
                    Qt.callLater(root.restoreVideoFocus)
                }
            }
        }
        function onGuestCursorReceived(bytes) {
            if (videoLoader.item) videoLoader.item.applyRelayedCursor(bytes)
            else root.pendingCursor = bytes
        }
        function onLaserModeChanged() {
            if (root.visible && root.duo && root.duo.guestActive && !root.duo.laserMode) {
                Qt.callLater(root.restoreVideoFocus)
            }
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

    // Solid full-window backdrop
    Rectangle {
        anchors.fill: parent
        color: "#090B12"
        z: 0
    }

    // ==================== 1. CLEAN LOBBY SCREEN ====================
    Item {
        id: lobbyView
        anchors.fill: parent
        visible: !root.inSession
        z: 2

        // Top Bar
        Item {
            id: lobbyHeader
            anchors.top: parent.top
            anchors.left: parent.left
            anchors.right: parent.right
            height: DesktopTokens.px(64)

            Row {
                anchors.left: parent.left
                anchors.leftMargin: DesktopTokens.px(28)
                anchors.verticalCenter: parent.verticalCenter
                spacing: DesktopTokens.px(10)

                Rectangle {
                    width: DesktopTokens.px(34)
                    height: DesktopTokens.px(34)
                    radius: DesktopTokens.px(10)
                    color: "#22FF3B5C"
                    border.width: 1
                    border.color: "#55FF3B5C"
                    DesktopGlyph {
                        anchors.centerIn: parent
                        width: DesktopTokens.px(16)
                        height: DesktopTokens.px(16)
                        icon: "desktop-coop.svg"
                    }
                }
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: "Valkyr Duo"
                    color: "#F5F7FF"
                    font.family: DesktopTokens.displayFont
                    font.pixelSize: DesktopTokens.px(18)
                    font.weight: Font.Black
                }
            }

            Rectangle {
                anchors.right: parent.right
                anchors.rightMargin: DesktopTokens.px(24)
                anchors.verticalCenter: parent.verticalCenter
                width: DesktopTokens.px(36)
                height: DesktopTokens.px(36)
                radius: DesktopTokens.px(10)
                color: closeLobbyHover.hovered ? "#24FFFFFF" : "#12FFFFFF"
                border.width: 1
                border.color: "#24FFFFFF"
                DesktopGlyph {
                    anchors.centerIn: parent
                    width: DesktopTokens.px(14)
                    height: DesktopTokens.px(14)
                    icon: "desktop-close.svg"
                }
                HoverHandler { id: closeLobbyHover; cursorShape: Qt.PointingHandCursor }
                TapHandler {
                    onTapped: if (root.duo) root.duo.closeGuestLobby()
                }
            }
        }

        // Centered Join Card
        Flickable {
            anchors.top: lobbyHeader.bottom
            anchors.bottom: parent.bottom
            anchors.left: parent.left
            anchors.right: parent.right
            contentWidth: width
            contentHeight: Math.max(height, joinCard.height + DesktopTokens.px(48))
            clip: true

            Rectangle {
                id: joinCard
                width: Math.min(DesktopTokens.px(460), parent.width - DesktopTokens.px(40))
                height: joinCardCol.implicitHeight + DesktopTokens.px(48)
                x: (parent.width - width) / 2
                y: height <= parent.height ? (parent.height - height) / 2 : DesktopTokens.px(20)
                radius: DesktopTokens.px(20)
                color: "#111626"
                border.width: 1
                border.color: "#24FFFFFF"

                Column {
                    id: joinCardCol
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: DesktopTokens.px(24)
                    spacing: DesktopTokens.px(14)

                    Text {
                        width: parent.width
                        text: qsTr("Unirse a una partida")
                        color: "#F5F7FF"
                        font.family: DesktopTokens.displayFont
                        font.pixelSize: DesktopTokens.px(24)
                        font.weight: Font.Black
                    }

                    Text {
                        width: parent.width
                        text: qsTr("Escribe el código de 6 letras o pega el enlace de invitación. Video y mando nativos sin necesidad de cuenta GeForce NOW.")
                        color: "#98A2BD"
                        font.family: DesktopTokens.bodyFont
                        font.pixelSize: DesktopTokens.px(12)
                        wrapMode: Text.WordWrap
                    }

                    // Back to the last room, one tap (remembered for 12 h).
                    Rectangle {
                        objectName: "duoGuestResumeCard"
                        width: parent.width
                        height: DesktopTokens.px(66)
                        radius: DesktopTokens.px(14)
                        color: "#1D2540"
                        visible: Boolean(root.duo && root.duo.lastGuestFresh && !root.duo.guestReconnecting)
                        Column {
                            anchors.left: parent.left
                            anchors.leftMargin: DesktopTokens.px(14)
                            anchors.right: resumeButton.left
                            anchors.rightMargin: DesktopTokens.px(10)
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: DesktopTokens.px(2)
                            Text {
                                text: qsTr("Tu última partida")
                                color: "#98A2BD"
                                font.family: DesktopTokens.bodyFont
                                font.pixelSize: DesktopTokens.px(11)
                            }
                            Text {
                                width: parent.width
                                elide: Text.ElideRight
                                text: root.duo ? qsTr("Sala de %1 · %2").arg(root.duo.lastGuestHost || qsTr("tu anfitrión")).arg(root.duo.lastGuestCode) : ""
                                color: "#F5F7FF"
                                font.family: DesktopTokens.bodyFont
                                font.pixelSize: DesktopTokens.px(14)
                                font.weight: Font.Bold
                            }
                        }
                        DesktopButton {
                            id: resumeButton
                            anchors.right: parent.right
                            anchors.rightMargin: DesktopTokens.px(12)
                            anchors.verticalCenter: parent.verticalCenter
                            primary: true
                            text: qsTr("Reconectar")
                            onClicked: if (root.duo) root.duo.rejoinLastGuest()
                        }
                    }

                    // Profile: picture + name, both shown to the host when joining.
                    Row {
                        objectName: "duoGuestProfileRow"
                        width: parent.width
                        spacing: DesktopTokens.px(12)

                        Item {
                            width: DesktopTokens.px(56)
                            height: width
                            DuoAvatar {
                                anchors.fill: parent
                                avatarId: root.duo ? root.duo.myAvatar : ""
                                fallbackName: guestNickField.text
                                ringColor: avatarHover.hovered ? "#FFB020" : "#33FFFFFF"
                            }
                            Rectangle {
                                anchors.right: parent.right
                                anchors.bottom: parent.bottom
                                width: DesktopTokens.px(20)
                                height: width
                                radius: width / 2
                                color: "#FF3B5C"
                                border.width: 2
                                border.color: "#111626"
                                Text { anchors.centerIn: parent; text: "✎"; color: "#FFFFFF"; font.pixelSize: DesktopTokens.px(10) }
                            }
                            HoverHandler { id: avatarHover; cursorShape: Qt.PointingHandCursor }
                            TapHandler { onTapped: guestAvatarPicker.open() }
                            Accessible.role: Accessible.Button
                            Accessible.name: qsTr("Elegir tu foto de perfil")
                        }

                        Column {
                            width: parent.width - DesktopTokens.px(68)
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: DesktopTokens.px(4)
                            Text {
                                text: qsTr("Tu nombre")
                                color: "#98A2BD"
                                font.family: DesktopTokens.bodyFont
                                font.pixelSize: DesktopTokens.px(11)
                                font.weight: Font.DemiBold
                            }
                            TextField {
                                id: guestNickField
                                width: parent.width
                                height: DesktopTokens.px(40)
                                maximumLength: 24
                                text: root.duo && root.duo.guestNickname !== "Invitado" ? root.duo.guestNickname : ""
                                placeholderText: qsTr("¿Cómo te llamas?")
                                color: "#F5F7FF"
                                placeholderTextColor: "#707B97"
                                font.pixelSize: DesktopTokens.px(13)
                                selectByMouse: true
                                background: Rectangle {
                                    radius: DesktopTokens.px(10)
                                    color: "#090C15"
                                    border.width: guestNickField.activeFocus ? 2 : 1
                                    border.color: guestNickField.activeFocus ? "#FF3B5C" : "#2A3248"
                                }
                                onTextEdited: if (root.duo && text.trim().length > 0) root.duo.setGuestNickname(text)
                                Keys.onReturnPressed: codeField.forceActiveFocus()
                            }
                        }
                    }

                    TextField {
                        id: codeField
                        width: parent.width
                        height: DesktopTokens.px(50)
                        placeholderText: qsTr("Código (ej. K7M2P9) o pega el enlace")
                        color: "#FFFFFF"
                        placeholderTextColor: "#707B97"
                        font.family: DesktopTokens.monoFont
                        font.pixelSize: DesktopTokens.px(16)
                        font.weight: Font.Bold
                        horizontalAlignment: TextInput.AlignHCenter
                        selectByMouse: true
                        background: Rectangle {
                            radius: DesktopTokens.px(12)
                            color: "#090C15"
                            border.width: codeField.activeFocus ? 2 : 1
                            border.color: codeField.activeFocus ? "#FF3B5C" : "#2A3248"
                        }
                        Keys.onReturnPressed: root.tryJoin(text)
                        Keys.onEnterPressed: root.tryJoin(text)
                    }

                    Row {
                        width: parent.width
                        spacing: DesktopTokens.px(10)

                        Rectangle {
                            width: Math.round((parent.width - DesktopTokens.px(10)) * 0.42)
                            height: DesktopTokens.px(44)
                            radius: DesktopTokens.px(12)
                            color: pasteHover.hovered ? "#22FFFFFF" : "#14FFFFFF"
                            border.width: 1
                            border.color: "#2CFFFFFF"
                            Text {
                                anchors.centerIn: parent
                                text: qsTr("Pegar enlace")
                                color: "#F5F7FF"
                                font.family: DesktopTokens.bodyFont
                                font.pixelSize: DesktopTokens.px(13)
                                font.weight: Font.Bold
                            }
                            HoverHandler { id: pasteHover; cursorShape: Qt.PointingHandCursor }
                            TapHandler {
                                onTapped: {
                                    if (!root.duo) return
                                    const pasted = root.duo.clipboardText()
                                    if (pasted.length > 0) {
                                        codeField.text = pasted
                                        root.tryJoin(pasted)
                                    }
                                }
                            }
                        }

                        Rectangle {
                            width: parent.width - Math.round((parent.width - DesktopTokens.px(10)) * 0.42) - DesktopTokens.px(10)
                            height: DesktopTokens.px(44)
                            radius: DesktopTokens.px(12)
                            color: codeField.text.trim().length === 0 || !root.nameReady
                                ? "#44FF3B5C"
                                : (joinNowHover.hovered ? "#FFFF4D6B" : "#FF3B5C")
                            Text {
                                anchors.centerIn: parent
                                text: qsTr("Unirme ahora")
                                color: "#FFFFFF"
                                font.family: DesktopTokens.bodyFont
                                font.pixelSize: DesktopTokens.px(13)
                                font.weight: Font.Bold
                            }
                            HoverHandler { id: joinNowHover; cursorShape: Qt.PointingHandCursor }
                            TapHandler {
                                onTapped: root.tryJoin(codeField.text)
                            }
                        }
                    }

                    // Live Controller Status Badge
                    Rectangle {
                        width: parent.width
                        height: DesktopTokens.px(36)
                        radius: DesktopTokens.px(10)
                        color: ControllerInput.controllerCount > 0 ? "#1A10B981" : "#12FFFFFF"
                        border.width: 1
                        border.color: ControllerInput.controllerCount > 0 ? "#4410B981" : "#1EFFFFFF"
                        Row {
                            anchors.centerIn: parent
                            spacing: DesktopTokens.px(8)
                            DesktopGlyph {
                                anchors.verticalCenter: parent.verticalCenter
                                width: DesktopTokens.px(14)
                                height: DesktopTokens.px(14)
                                icon: "desktop-gamepad.svg"
                            }
                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                text: ControllerInput.controllerCount > 0
                                    ? qsTr("Mando conectado (%1) · listo para jugar").arg(ControllerInput.controllerCount)
                                    : qsTr("Conecta un mando USB/Bluetooth o juega con teclado y ratón")
                                color: ControllerInput.controllerCount > 0 ? "#6EE7B7" : "#98A2BD"
                                font.family: DesktopTokens.bodyFont
                                font.pixelSize: DesktopTokens.px(11)
                                font.weight: Font.DemiBold
                            }
                        }
                    }

                    // Error Message
                    Rectangle {
                        visible: Boolean(root.duo && root.duo.lastError.length > 0)
                        width: parent.width
                        height: errTxt.implicitHeight + DesktopTokens.px(18)
                        radius: DesktopTokens.px(10)
                        color: "#22FF3B5C"
                        border.width: 1
                        border.color: "#66FF3B5C"
                        Text {
                            id: errTxt
                            anchors.fill: parent
                            anchors.margins: DesktopTokens.px(9)
                            text: root.duo ? root.duo.lastError : ""
                            color: "#FFB4C0"
                            font.family: DesktopTokens.bodyFont
                            font.pixelSize: DesktopTokens.px(11)
                            wrapMode: Text.WordWrap
                        }
                    }

                    // Collapsible Options Drawer (hides technical server URL from normal users)
                    Item {
                        width: parent.width
                        height: DesktopTokens.px(24)
                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: root.showOptions ? qsTr("Ocultar opciones ▴") : qsTr("Opciones ▾")
                            color: "#98A2BD"
                            font.family: DesktopTokens.bodyFont
                            font.pixelSize: DesktopTokens.px(12)
                            font.weight: Font.DemiBold
                        }
                        Text {
                            visible: Boolean(root.duo && root.duo.relayUrl.length > 0 && !root.showOptions)
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTr("Servidor guardado")
                            color: "#6EE7B7"
                            font.family: DesktopTokens.bodyFont
                            font.pixelSize: DesktopTokens.px(11)
                            font.weight: Font.DemiBold
                        }
                        MouseArea {
                            anchors.fill: parent
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.showOptions = !root.showOptions
                        }
                    }

                    Column {
                        visible: root.showOptions
                        width: parent.width
                        spacing: DesktopTokens.px(10)


                        Rectangle {
                            width: parent.width
                            height: DesktopTokens.px(42)
                            radius: DesktopTokens.px(10)
                            color: "#0E1322"
                            border.width: 1
                            border.color: root.controllerOnlyChoice ? "#668B5CF6" : "#1EFFFFFF"
                            Row {
                                anchors.fill: parent
                                anchors.leftMargin: DesktopTokens.px(12)
                                anchors.rightMargin: DesktopTokens.px(12)
                                spacing: DesktopTokens.px(8)
                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: parent.width - DesktopTokens.px(48)
                                    text: qsTr("Modo Solo Mando (si miras por Discord)")
                                    color: "#DCE3F7"
                                    font.pixelSize: DesktopTokens.px(11)
                                    font.weight: Font.DemiBold
                                    elide: Text.ElideRight
                                }
                                Rectangle {
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: DesktopTokens.px(36)
                                    height: DesktopTokens.px(20)
                                    radius: DesktopTokens.px(10)
                                    color: root.controllerOnlyChoice ? "#8B5CF6" : "#2A3248"
                                    Rectangle {
                                        width: DesktopTokens.px(14)
                                        height: DesktopTokens.px(14)
                                        radius: DesktopTokens.px(7)
                                        anchors.verticalCenter: parent.verticalCenter
                                        x: root.controllerOnlyChoice ? parent.width - width - 3 : 3
                                        color: "#FFFFFF"
                                    }
                                }
                            }
                            MouseArea {
                                anchors.fill: parent
                                cursorShape: Qt.PointingHandCursor
                                onClicked: root.controllerOnlyChoice = !root.controllerOnlyChoice
                            }
                        }

                        Column {
                            width: parent.width
                            spacing: DesktopTokens.px(4)
                            Text {
                                text: qsTr("Servidor (avanzado · se guarda automáticamente al pegar enlace)")
                                color: "#98A2BD"
                                font.pixelSize: DesktopTokens.px(11)
                                font.weight: Font.DemiBold
                            }
                            TextField {
                                id: guestRelayField
                                width: parent.width
                                height: DesktopTokens.px(38)
                                text: root.duo ? root.duo.relayUrl : ""
                                placeholderText: "https://valkyr-duo-relay.tu-cuenta.workers.dev"
                                color: "#F5F7FF"
                                placeholderTextColor: "#707B97"
                                font.pixelSize: DesktopTokens.px(11)
                                background: Rectangle {
                                    radius: DesktopTokens.px(9)
                                    color: "#090C15"
                                    border.color: guestRelayField.activeFocus ? "#FF3B5C" : "#24FFFFFF"
                                }
                                onTextEdited: if (root.duo) root.duo.setRelayUrl(text)
                            }
                        }
                    }
                }
            }
        }
    }

    // ==================== 2. LIVE NATIVE VIDEO & CONTROL STAGE ====================
    Item {
        id: stageView
        anchors.fill: parent
        visible: root.inSession
        z: 4

        // Native GPU Hardware Video Surface (D3D11 on Windows / VideoToolbox+Metal on macOS / VAAPI on Linux)
        Loader {
            id: videoLoader
            anchors.fill: parent
            active: root.visible && root.inSession
            z: 1
            sourceComponent: StreamVideoItem {
                id: guestVideoSurface
                objectName: "valkyrDuoGuestVideoSurface"
                anchors.fill: parent
                visible: true
                enabled: true
                focus: Boolean(root.duo && root.duo.guestActive && !root.duo.laserMode)
                inputEnabled: Boolean(root.duo && root.duo.guestActive && root.duo.guestCanControl
                    && !root.duo.laserMode && !root.overlayOpen)
                videoSize: Qt.size(1920, 1080)
                // Without the host's permission keyboard/mouse would go nowhere: keep the cursor free.
                macPointerLockEnabled: ShellStore.settings.macPointerLockEnabled !== false
                    && root.kbmAllowed && root.pointerLockWanted
                shortcutBindings: root.guestShortcutBindings()
                onLocalShortcutRequested: action => root.applyGuestShortcut(action)
                keyboardLayout: "en-US"
                Component.onCompleted: {
                    if (Qt.platform.os === "windows") useGuestCursor()
                    if (root.pendingCursor !== null) {
                        applyRelayedCursor(root.pendingCursor)
                        root.pendingCursor = null
                    }
                    forceActiveFocus()
                    resynchronizeInput()
                }
            }
        }

        // Controller-Only Clean Backdrop (sits over StreamVideoItem while keeping input active)
        Rectangle {
            anchors.fill: parent
            visible: Boolean(root.duo && root.duo.guestActive && root.duo.guestControllerOnly)
            color: "#090C14"
            z: 5

            Column {
                anchors.centerIn: parent
                spacing: DesktopTokens.px(12)
                width: Math.min(DesktopTokens.px(480), parent.width - DesktopTokens.px(48))

                Rectangle {
                    anchors.horizontalCenter: parent.horizontalCenter
                    width: DesktopTokens.px(56)
                    height: DesktopTokens.px(56)
                    radius: DesktopTokens.px(16)
                    color: "#228B5CF6"
                    border.width: 1
                    border.color: "#668B5CF6"
                    DesktopGlyph {
                        anchors.centerIn: parent
                        width: DesktopTokens.px(26)
                        height: DesktopTokens.px(26)
                        icon: "desktop-gamepad.svg"
                    }
                }

                Text {
                    width: parent.width
                    horizontalAlignment: Text.AlignHCenter
                    text: root.duo && root.duo.guestGameTitle.length > 0
                        ? qsTr("%1 · Modo Solo Mando").arg(root.duo.guestGameTitle)
                        : qsTr("Valkyr Duo · Modo Solo Mando")
                    color: "#F5F7FF"
                    font.family: DesktopTokens.displayFont
                    font.pixelSize: DesktopTokens.px(22)
                    font.weight: Font.Black
                    wrapMode: Text.WordWrap
                }

                Text {
                    width: parent.width
                    horizontalAlignment: Text.AlignHCenter
                    text: root.duo && root.duo.guestCanControl
                        ? qsTr("Tienes el mando activo. Usa tu control USB/Bluetooth con latencia mínima.")
                        : qsTr("Juega %1. Pide el mando con %2 o desde el menú Duo (%3 o Guide).").arg(
                            root.duo ? (root.duo.guestHostChar || root.hostLabel) : qsTr("Anfitrión"))
                            .arg(root.keyLabel(root.shortcutTurn)).arg(root.keyLabel(root.shortcutMenu))
                    color: "#98A2BD"
                    font.family: DesktopTokens.bodyFont
                    font.pixelSize: DesktopTokens.px(13)
                    wrapMode: Text.WordWrap
                }
            }
        }

        // Connecting / Waiting for Video Overlay
        Rectangle {
            anchors.fill: parent
            visible: Boolean(root.duo && (root.duo.guestConnecting
                || (root.duo.guestActive && !root.duo.guestControllerOnly && !root.duo.guestHasVideo)))
            color: "#D9090C14"
            z: 6

            Column {
                anchors.centerIn: parent
                spacing: DesktopTokens.px(14)

                BusyIndicator {
                    anchors.horizontalCenter: parent.horizontalCenter
                    running: parent.parent.visible
                }
                DuoAvatar {
                    anchors.horizontalCenter: parent.horizontalCenter
                    visible: Boolean(root.duo && root.duo.guestHostConnected && root.duo.guestHostAvatar)
                    width: DesktopTokens.px(84)
                    height: width
                    ringWidth: 3
                    ringColor: "#D9DEEA"
                    avatarId: root.duo ? root.duo.guestHostAvatar : ""
                }
                Text {
                    anchors.horizontalCenter: parent.horizontalCenter
                    text: !root.duo || root.duo.guestConnecting
                        ? qsTr("Conectando a la sala %1...").arg(root.duo ? root.duo.guestRoomCode : "")
                        : (!root.duo.guestHostConnected
                            ? qsTr("Sala %1 · Esperando al anfitrión...").arg(root.duo.guestRoomCode)
                            : qsTr("Conectado con %1 · Iniciando video nativo...").arg(root.duo.guestHostName))
                    color: "#F5F7FF"
                    font.family: DesktopTokens.bodyFont
                    font.pixelSize: DesktopTokens.px(16)
                    font.weight: Font.Bold
                }
                Text {
                    anchors.horizontalCenter: parent.horizontalCenter
                    text: qsTr("Decodificación por hardware activada")
                    color: "#98A2BD"
                    font.family: DesktopTokens.bodyFont
                    font.pixelSize: DesktopTokens.px(12)
                }
            }
        }

        // Optional Laser Pointer Capture Layer
        MouseArea {
            anchors.fill: parent
            visible: Boolean(root.duo && root.duo.guestActive && root.duo.laserMode)
            cursorShape: Qt.CrossCursor
            z: 10
            onPressed: mouse => {
                if (root.duo && width > 0 && height > 0) {
                    root.duo.guestSendLaserPing(mouse.x / width, mouse.y / height)
                }
            }
        }

        DuoLaserPings {
            anchors.fill: parent
            model: laserPingsModel
            z: 12
        }

        // Turn feedback without buttons on the game: a light runs along the edge when the turn
        // changes, and a barely visible border stays while the host plays.
        DuoEdgeGlow {
            id: turnEdge
            anchors.fill: parent
            z: 16
            resting: root.relayTurns && !root.duo.guestCanControl
            restColor: root.theirsColor
        }

        DuoToast {
            id: guestToast
            anchors.top: parent.top
            anchors.topMargin: 18
            anchors.horizontalCenter: parent.horizontalCenter
            z: 20
        }
    }

    // Reconnecting after an unexpected drop.
    Rectangle {
        objectName: "duoGuestReconnecting"
        visible: Boolean(root.duo && root.duo.guestReconnecting)
        z: 60
        anchors.top: parent.top
        anchors.topMargin: DesktopTokens.px(18)
        anchors.horizontalCenter: parent.horizontalCenter
        width: reconnectRow.implicitWidth + DesktopTokens.px(28)
        height: DesktopTokens.px(48)
        radius: height / 2
        color: "#EE161B2E"
        border.width: 1
        border.color: "#33FFFFFF"
        Row {
            id: reconnectRow
            anchors.centerIn: parent
            spacing: DesktopTokens.px(12)
            BusyIndicator { running: parent.parent.visible; width: DesktopTokens.px(22); height: width; anchors.verticalCenter: parent.verticalCenter }
            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: root.duo ? qsTr("Reconectando con %1…").arg(root.duo.lastGuestHost || qsTr("el anfitrión")) : ""
                color: "#F5F7FF"
                font.family: DesktopTokens.bodyFont
                font.pixelSize: DesktopTokens.px(14)
                font.weight: Font.Bold
            }
            DesktopButton {
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Cancelar")
                onClicked: if (root.duo) root.duo.cancelGuestReconnect()
            }
        }
    }

    // ---- Duo menu (Ctrl+G, or Guide on the controller): frees the mouse and gathers every
    // session action. Same rows and theme colours as the stream menu; arrows / D-pad move,
    // Enter / A selects, Esc / B closes. ----
    Rectangle {
        id: guestMenu
        objectName: "duoGuestMenu"
        anchors.fill: parent
        visible: root.showMenu && root.inSession
        z: 70
        color: "#99000000"
        readonly property var navItems: [resumeRow, turnActionRow, takeStreamRow, diceActionRow, laserActionRow,
            statsActionRow, pointerActionRow, leaveActionRow]
        onVisibleChanged: if (visible) {
            if (!AppController.reducedMotion) menuOpenAnimation.restart()
            Qt.callLater(() => {
                const first = Nav.first(guestMenu.navItems)
                if (first) first.forceActiveFocus()
            })
        }
        // The panel rises a few pixels and fades in, like the stream drawer slides in.
        ParallelAnimation {
            id: menuOpenAnimation
            NumberAnimation { target: guestMenu; property: "opacity"; from: 0; to: 1; duration: 160; easing.type: Easing.OutCubic }
            NumberAnimation { target: menuPanel; property: "scale"; from: 0.96; to: 1; duration: 220; easing.type: Easing.OutCubic }
            NumberAnimation { target: menuPanel; property: "anchors.verticalCenterOffset"; from: 10; to: 0; duration: 220; easing.type: Easing.OutCubic }
        }
        MouseArea {
            anchors.fill: parent
            onClicked: root.closeMenu()
        }
        FocusScope {
            id: menuPanel
            anchors.centerIn: parent
            width: Math.min(420, parent.width - 40)
            height: menuCol.implicitHeight + 40
            focus: guestMenu.visible
            Rectangle {
                anchors.fill: parent
                radius: 20
                color: Theme.lightMode ? Theme.shell : "#FC0A0E15"
                border.width: 1
                border.color: DesktopTokens.seam
            }
            MouseArea { anchors.fill: parent }
            Column {
                id: menuCol
                x: 20; y: 20
                width: parent.width - 40
                spacing: 8
                Row {
                    width: parent.width
                    spacing: 12
                    DuoAvatar {
                        visible: Boolean(root.duo && root.duo.guestHostAvatar)
                        width: visible ? 40 : 0
                        height: 40
                        anchors.verticalCenter: parent.verticalCenter
                        avatarId: root.duo ? root.duo.guestHostAvatar : ""
                        fallbackName: root.hostLabel
                        ringColor: DesktopTokens.seam
                    }
                    Column {
                        width: parent.width - 52
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 2
                        Text {
                            width: parent.width
                            text: root.duo && root.duo.guestGameTitle.length > 0 ? root.duo.guestGameTitle : "Valkyr Duo"
                            color: DesktopTokens.textHigh
                            font.family: DesktopTokens.displayFont
                            font.pixelSize: 18
                            font.weight: Font.Black
                            elide: Text.ElideRight
                        }
                        Text {
                            width: parent.width
                            text: root.statusLine
                            color: DesktopTokens.textMuted
                            font.family: DesktopTokens.bodyFont
                            font.pixelSize: 12
                            elide: Text.ElideRight
                        }
                    }
                }
                Item { width: 1; height: 4 }
                DuoMenuRow {
                    id: resumeRow
                    glyph: "desktop-play.svg"
                    title: qsTr("Volver al juego")
                    shortcutText: "Ctrl+G"
                    onClicked: root.closeMenu()
                }
                DuoMenuRow {
                    id: turnActionRow
                    objectName: "duoGuestTurnRow"
                    visible: root.relayTurns
                    enabled: !(root.duo && !root.duo.guestCanControl && root.duo.guestPendingRequest)
                    tone: root.duo && root.duo.guestCanControl ? "" : "accent"
                    glyph: root.duo && root.duo.guestCanControl ? "rescue" : "request"
                    title: !root.duo ? ""
                        : root.duo.guestCanControl ? qsTr("¡Sálvame! Devolver el mando")
                        : root.duo.guestPendingRequest ? qsTr("Pidiendo el mando…")
                        : qsTr("Pedir el mando")
                    subtitle: !root.duo ? ""
                        : root.duo.guestCanControl ? qsTr("%1 toma el control al instante").arg(root.hostLabel)
                        : qsTr("%1 decide si te lo pasa").arg(root.hostLabel)
                    shortcutText: "Ctrl+Shift+R"
                    onClicked: {
                        root.turnAction()
                        root.closeMenu()
                    }
                }
                DuoMenuRow {
                    id: takeStreamRow
                    objectName: "duoGuestTakeStreamRow"
                    // Only the owner asks for the stream back; it comes as a normal stream on
                    // this computer and the other side goes back to watching the retransmission.
                    visible: Boolean(root.duo && root.duo.streamOwner && root.duo.guestHostConnected
                        && root.duo.peerCanHoldStream)
                    enabled: ShellStore.duoHandoff.canRequest
                    glyph: "video"
                    title: qsTr("Retomar la transmisión original")
                    subtitle: ShellStore.duoHandoff.busy ? qsTr("Cambiando…")
                        : qsTr("Vuelve a tu equipo; %1 recibe tu retransmisión").arg(root.hostLabel)
                    onClicked: {
                        ShellStore.duoHandoff.request()
                        root.closeMenu()
                    }
                }
                DuoMenuRow {
                    id: diceActionRow
                    visible: Boolean(root.duo && root.duo.guestHostConnected)
                    glyph: "dice"
                    title: qsTr("Dados")
                    subtitle: qsTr("Decidan a la suerte quién juega")
                    onClicked: {
                        root.showMenu = false
                        if (root.duo) root.duo.openDice()
                    }
                }
                DuoMenuRow {
                    id: laserActionRow
                    visible: Boolean(root.duo && root.duo.guestActive && !root.duo.guestControllerOnly)
                    glyph: "laser"
                    title: qsTr("Láser")
                    subtitle: qsTr("Señala un punto de la pantalla con un clic")
                    switchVisible: true
                    switchOn: Boolean(root.duo && root.duo.laserMode)
                    onClicked: if (root.duo) root.duo.toggleLaserMode()
                }
                DuoMenuRow {
                    id: statsActionRow
                    glyph: "desktop-sliders.svg"
                    title: root.health.advise ? qsTr("Red saturada · ver datos") : qsTr("Estadísticas")
                    switchVisible: true
                    switchOn: root.showStats
                    shortcutText: root.shortcutStats
                    onClicked: root.showStats = !root.showStats
                }
                DuoMenuRow {
                    id: pointerActionRow
                    visible: root.kbmAllowed && Qt.platform.os === "osx"
                    glyph: "lock"
                    title: qsTr("Atrapar el mouse en el juego")
                    switchVisible: true
                    switchOn: root.pointerLockWanted
                    shortcutText: root.shortcutPointer
                    onClicked: root.pointerLockWanted = !root.pointerLockWanted
                }
                Text {
                    width: parent.width
                    visible: !root.kbmAllowed
                    topPadding: 2
                    text: qsTr("El anfitrión no activó «Teclado y ratón del invitado»: juega con mando.")
                    color: DesktopTokens.textMuted
                    font.family: DesktopTokens.bodyFont
                    font.pixelSize: 11
                    wrapMode: Text.WordWrap
                }
                Item { width: 1; height: 4 }
                DuoMenuRow {
                    id: leaveActionRow
                    tone: "danger"
                    glyph: "desktop-logout.svg"
                    title: qsTr("Salir de la partida")
                    shortcutText: String(ShellStore.settings.shortcutStopStream ?? "Ctrl+Shift+Q")
                    onClicked: {
                        root.showMenu = false
                        root.confirmLeave = true
                    }
                }
                Row {
                    topPadding: 6
                    spacing: 16
                    readonly property bool pad: AppController.inputMode === "controller"
                    DesktopKeyHint { visible: !parent.pad; keyText: "↑ ↓"; shortcut: "Up+Down"; label: qsTr("Move"); compact: true }
                    DesktopKeyHint { visible: !parent.pad; keyText: "Enter"; label: qsTr("Select"); compact: true }
                    DesktopKeyHint { visible: !parent.pad; keyText: "Esc"; label: qsTr("Back"); compact: true }
                    ControllerGlyph { visible: parent.pad; glyph: "A"; label: qsTr("Select"); glyphSize: 18; labelPixelSize: 11; labelWeight: Font.DemiBold; glyphColor: DesktopTokens.mint }
                    ControllerGlyph { visible: parent.pad; glyph: "B"; label: qsTr("Back"); glyphSize: 18; labelPixelSize: 11; labelWeight: Font.DemiBold; glyphColor: DesktopTokens.danger }
                }
            }
            Keys.onPressed: event => {
                let target = null
                if (event.key === Qt.Key_Escape || event.key === Qt.Key_Back || event.key === Qt.Key_Menu) {
                    root.closeMenu()
                    event.accepted = true
                    return
                }
                if (event.key === Qt.Key_Up) target = Nav.next(guestMenu.navItems, "up")
                else if (event.key === Qt.Key_Down) target = Nav.next(guestMenu.navItems, "down")
                else if (event.key === Qt.Key_Tab) target = Nav.next(guestMenu.navItems, "down")
                else if (event.key === Qt.Key_Backtab) target = Nav.next(guestMenu.navItems, "up")
                else return
                if (target) target.forceActiveFocus()
                event.accepted = true
            }
        }
    }

    // ---- Stats (Ctrl+N): heads-up card, does not take the input ----
    Rectangle {
        objectName: "duoGuestStats"
        visible: root.showStats && root.inSession
        anchors.left: parent.left
        anchors.top: parent.top
        anchors.margins: DesktopTokens.px(16)
        z: 60
        width: statsCol.implicitWidth + DesktopTokens.px(24)
        height: statsCol.implicitHeight + DesktopTokens.px(20)
        radius: DesktopTokens.px(12)
        color: "#D90C101C"
        border.width: 1
        border.color: "#26FFFFFF"
        Column {
            id: statsCol
            anchors.centerIn: parent
            spacing: DesktopTokens.px(3)
            Repeater {
                model: root.duo ? [
                    qsTr("Ping al anfitrión: %1").arg(root.duo.guestRttMs > 0 ? root.duo.guestRttMs + " ms" : "—"),
                    qsTr("Ruta: %1").arg(String(root.duo.guestTransportPath || "").toUpperCase()),
                    root.health.peak === undefined ? "" : qsTr("Pico de cola %1 ms · lote de entrada %2").arg(root.health.peak).arg(root.health.inputBatch),
                    root.health.videoGap || root.health.audioGap ? qsTr("Intervalo máx. vídeo/audio %1/%2 ms").arg(root.health.videoGap).arg(root.health.audioGap) : "",
                    root.duo.guestRate > 0 ? qsTr("Auto · objetivo %1 Mbps").arg((root.duo.guestRate / 1000).toFixed(1)) : root.health.advise ? qsTr("Red saturada · comprueba Auto en el Mac anfitrión") : "",
                    qsTr("Modo: %1 · turno: %2").arg(root.duo.guestMode).arg(root.duo.guestTurn),
                    qsTr("Video: %1").arg(root.duo.guestControllerOnly ? qsTr("solo mando")
                        : root.duo.guestHasVideo ? qsTr("recibiendo") : qsTr("esperando")),
                    qsTr("Teclado y ratón: %1").arg(!root.kbmAllowed ? qsTr("no permitido por el anfitrión")
                        : !root.duo.guestCanControl ? qsTr("permitido, esperando tu turno")
                        : videoLoader.item && videoLoader.item.captureActive ? qsTr("activo") : qsTr("haz clic en el video")),
                    qsTr("%1 oculta · %2 menú").arg(root.shortcutStats).arg(root.shortcutMenu)
                ].filter(line => line.length > 0) : []
                delegate: Text {
                    required property string modelData
                    text: modelData
                    color: "#E6EAF5"
                    font.family: Theme.monoFont
                    font.pixelSize: DesktopTokens.px(11)
                }
            }
        }
    }

    // ---- Short notices instead of anything fixed at the bottom of the game ----
    // Turn changes are only the edge light: no text over the game, so nobody is pulled out of it.
    onTurnKeyChanged: if (turnKey !== "" && inSession) turnEdge.sweep(turnKey === "guest" ? mineColor : theirsColor)
    onInSessionChanged: {
        if (!inSession) {
            showMenu = false
            showStats = false
            pointerLockWanted = true
            welcomed = false
        }
    }
    // First video frame: say once where the menu is, then keep the screen clean.
    property bool welcomed: false
    readonly property bool videoReady: Boolean(duo && duo.guestActive && (duo.guestHasVideo || duo.guestControllerOnly))
    onVideoReadyChanged: if (videoReady && !welcomed) {
        welcomed = true
        guestToast.show(qsTr("Conectado con %1").arg(root.hostLabel),
            qsTr("%1 o Guide en el mando: menú Duo").arg(root.keyLabel(root.shortcutMenu)), root.mineColor, 4200)
    }

    // "¿Salir de la partida?" — leaving by accident is the most common way to lose a session.
    Rectangle {
        objectName: "duoGuestLeaveConfirm"
        anchors.fill: parent
        visible: root.confirmLeave && root.inSession
        z: 80
        color: "#99000000"
        MouseArea { anchors.fill: parent; onClicked: root.confirmLeave = false }
        Rectangle {
            anchors.centerIn: parent
            width: Math.min(DesktopTokens.px(400), parent.width - DesktopTokens.px(40))
            height: leaveCol.implicitHeight + DesktopTokens.px(44)
            radius: DesktopTokens.px(20)
            color: "#161B2E"
            border.width: 1
            border.color: "#24FFFFFF"
            MouseArea { anchors.fill: parent }
            Column {
                id: leaveCol
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.top: parent.top
                anchors.margins: DesktopTokens.px(22)
                spacing: DesktopTokens.px(12)
                Text {
                    width: parent.width
                    text: qsTr("¿Salir de la partida?")
                    color: "#F5F7FF"
                    font.family: DesktopTokens.displayFont
                    font.pixelSize: DesktopTokens.px(20)
                    font.weight: Font.Black
                }
                Text {
                    width: parent.width
                    wrapMode: Text.WordWrap
                    text: qsTr("Podrás volver a entrar con «Reconectar» mientras la sala siga abierta.")
                    color: "#B8C0D6"
                    font.family: DesktopTokens.bodyFont
                    font.pixelSize: DesktopTokens.px(13)
                }
                Row {
                    anchors.right: parent.right
                    spacing: DesktopTokens.px(10)
                    DesktopButton {
                        id: stayButton
                        text: qsTr("Seguir jugando")
                        primary: true
                        onClicked: root.confirmLeave = false
                    }
                    DesktopButton {
                        text: qsTr("Salir")
                        danger: true
                        onClicked: {
                            root.confirmLeave = false
                            if (root.duo) root.duo.closeGuestLobby()
                        }
                    }
                }
            }
        }
        onVisibleChanged: if (visible) stayButton.forceActiveFocus()
    }

    DesktopDuoDiceTable {
        anchors.fill: parent
        hostName: root.duo ? (root.duo.guestHostName || qsTr("Anfitrión")) : ""
        guestName: root.duo ? (root.duo.guestNickname || qsTr("Invitada")) : ""
        onClosed: root.restoreVideoFocus()
    }

    Keys.onPressed: event => {
        if (event.key !== Qt.Key_Escape || !root.duo)
            return
        // In a session Escape belongs to the game (pause menus), so only the HUD "Salir" asks to leave.
        if (root.confirmLeave) {
            root.confirmLeave = false
            event.accepted = true
        } else if (!root.inSession) {
            root.duo.closeGuestLobby()
            event.accepted = true
        }
    }
}
