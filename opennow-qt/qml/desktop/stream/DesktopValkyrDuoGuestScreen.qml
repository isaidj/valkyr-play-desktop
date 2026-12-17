pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Window
import OpenNOW
import "DuoAvatarCatalog.js" as Catalog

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
    property bool pointerLockWanted: true
    readonly property bool kbmAllowed: Boolean(duo && duo.guestAllowKbMouse)
    readonly property bool overlayOpen: showMenu || confirmLeave
    readonly property string shortcutPointer: String(ShellStore.settings.shortcutTogglePointerLock ?? "F8")
    readonly property string shortcutStats: String(ShellStore.settings.shortcutToggleStats ?? "Ctrl+N")
    readonly property string shortcutMenu: "Ctrl+G"

    function guestShortcutBindings() {
        return {
            "guide": [root.shortcutMenu],
            "toggle-pointer-lock": [root.shortcutPointer],
            "toggle-stats": [root.shortcutStats],
            "request-exit": [String(ShellStore.settings.shortcutStopStream ?? "Ctrl+Shift+Q")]
        }
    }

    function applyGuestShortcut(action) {
        if (action === "guide") {
            root.showMenu = !root.showMenu
            if (!root.showMenu) Qt.callLater(root.restoreVideoFocus)
        } else if (action === "toggle-stats") {
            root.showStats = !root.showStats
        } else if (action === "toggle-pointer-lock") {
            if (Qt.platform.os === "osx") {
                root.pointerLockWanted = !root.pointerLockWanted
            } else if (videoLoader.item) {
                videoLoader.item.togglePointerLock()
            }
            Qt.callLater(root.restoreVideoFocus)
        } else if (action === "request-exit") {
            root.confirmLeave = true
        }
    }

    // While the menu or the leave card is open the stream lets go of the mouse; these keep the
    // same shortcuts working there (the video surface handles them while it has the input).
    Shortcut {
        sequences: [root.shortcutMenu]
        enabled: root.inSession && root.overlayOpen
        onActivated: {
            root.confirmLeave = false
            root.applyGuestShortcut("guide")
        }
    }
    Shortcut {
        sequences: [root.shortcutStats]
        enabled: root.inSession && root.overlayOpen
        onActivated: root.applyGuestShortcut("toggle-stats")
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
                        : qsTr("Viendo el turno de %1. Pulsa \"Pedir mando\" cuando quieras entrar.").arg(
                            root.duo ? (root.duo.guestHostChar || root.duo.guestHostName || qsTr("Anfitrión")) : qsTr("Anfitrión"))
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

        // Animated Laser Ping Ripples
        Repeater {
            model: laserPingsModel
            delegate: Item {
                id: pingDelegate
                required property double nx
                required property double ny
                required property string pingColor
                required property string pingLabel
                x: pingDelegate.nx * stageView.width
                y: pingDelegate.ny * stageView.height
                z: 12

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

        // Sleek Floating Top HUD Bar
        Rectangle {
            id: guestHudPill
            anchors.top: parent.top
            anchors.topMargin: 16
            anchors.horizontalCenter: parent.horizontalCenter
            z: 18
            height: 38
            width: hudRow.implicitWidth + 24
            radius: 19
            color: "#DF0C101C"
            border.width: 1.2
            border.color: !root.duo ? "#66FFFFFF"
                : !root.duo.guestHostConnected ? "#88F59E0B"
                : root.duo.guestMode === "copilot" ? "#998B5CF6"
                : root.duo.guestMode === "player2" ? "#9938BDF8"
                : root.duo.guestCanControl ? "#9910B981" : "#6698A2BD"

            Row {
                id: hudRow
                anchors.centerIn: parent
                spacing: 10

                Rectangle {
                    width: 8; height: 8; radius: 4
                    anchors.verticalCenter: parent.verticalCenter
                    color: !root.duo || !root.duo.guestHostConnected ? "#F59E0B"
                        : root.duo.guestCanControl ? "#10B981" : "#38BDF8"
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: {
                        if (!root.duo) return ""
                        if (!root.duo.guestHostConnected)
                            return qsTr("Sala %1 · Esperando anfitrión").arg(root.duo.guestRoomCode)
                        if (root.duo.guestMode === "copilot")
                            return qsTr("Copiloto activo")
                        if (root.duo.guestMode === "player2")
                            return qsTr("Jugador 2")
                        if (root.duo.guestCanControl) {
                            const who = root.duo.guestGuestChar || qsTr("Tu turno")
                            return who === qsTr("Tu turno") ? who : qsTr("Tu turno · %1").arg(who)
                        }
                        const hostLabel = root.duo.guestHostChar || root.duo.guestHostName || qsTr("Anfitrión")
                        return qsTr("Turno de %1").arg(hostLabel)
                    }
                    color: "#F5F7FF"
                    font.family: DesktopTokens.bodyFont
                    font.pixelSize: 12
                    font.weight: Font.Bold
                }

                Text {
                    visible: Boolean(root.duo && root.duo.guestRttMs > 0)
                    anchors.verticalCenter: parent.verticalCenter
                    text: root.duo
                        ? (root.duo.guestRttMs + " ms · " + root.duo.guestTransportPath.toUpperCase())
                        : ""
                    color: "#98A2BD"
                    font.family: Theme.monoFont
                    font.pixelSize: 11
                }

                // Pedir mando (when Relay mode & Host has turn)
                Rectangle {
                    visible: Boolean(root.duo && root.duo.guestHostConnected
                        && root.duo.guestMode === "relay" && !root.duo.guestCanControl)
                    width: reqBtnTxt.implicitWidth + 16
                    height: 26
                    radius: 13
                    anchors.verticalCenter: parent.verticalCenter
                    color: root.duo && root.duo.guestPendingRequest ? "#3338BDF8" : "#5538BDF8"
                    border.color: "#9938BDF8"
                    Text {
                        id: reqBtnTxt
                        anchors.centerIn: parent
                        text: root.duo && root.duo.guestPendingRequest ? qsTr("Pidiendo...") : qsTr("Pedir mando")
                        color: "#FFFFFF"
                        font.pixelSize: 11
                        font.weight: Font.Bold
                    }
                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        enabled: Boolean(root.duo && !root.duo.guestPendingRequest)
                        onClicked: {
                            if (root.duo) root.duo.guestRequestControl()
                            root.restoreVideoFocus()
                        }
                    }
                }

                // ¡Sálvame! Panic Handoff (when Relay mode & Guest has turn)
                Rectangle {
                    visible: Boolean(root.duo && root.duo.guestHostConnected
                        && root.duo.guestMode === "relay" && root.duo.guestCanControl)
                    width: panicBtnTxt.implicitWidth + 16
                    height: 26
                    radius: 13
                    anchors.verticalCenter: parent.verticalCenter
                    color: "#DDFF3B5C"
                    Text {
                        id: panicBtnTxt
                        anchors.centerIn: parent
                        text: qsTr("¡Sálvame!")
                        color: "#FFFFFF"
                        font.pixelSize: 11
                        font.weight: Font.Bold
                    }
                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            if (root.duo) root.duo.guestPanicHandoff()
                            root.restoreVideoFocus()
                        }
                    }
                }

                // Dados: decide whose turn it is
                Rectangle {
                    visible: Boolean(root.duo && root.duo.guestHostConnected)
                    width: diceTxt.implicitWidth + 14
                    height: 26
                    radius: 13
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
                            root.restoreVideoFocus()
                        }
                    }
                }

                // Láser Toggle
                Rectangle {
                    visible: Boolean(root.duo && root.duo.guestActive && !root.duo.guestControllerOnly)
                    width: laserBtnTxt.implicitWidth + 14
                    height: 26
                    radius: 13
                    anchors.verticalCenter: parent.verticalCenter
                    color: (root.duo && root.duo.laserMode) ? "#5538BDF8" : "#18FFFFFF"
                    border.color: (root.duo && root.duo.laserMode) ? "#38BDF8" : "#26FFFFFF"
                    Text {
                        id: laserBtnTxt
                        anchors.centerIn: parent
                        text: qsTr("Láser")
                        color: "#FFFFFF"
                        font.pixelSize: 11
                        font.weight: Font.Bold
                    }
                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            if (root.duo) root.duo.toggleLaserMode()
                            root.restoreVideoFocus()
                        }
                    }
                }

                // Salir
                Rectangle {
                    width: leaveBtnTxt.implicitWidth + 16
                    height: 26
                    radius: 13
                    anchors.verticalCenter: parent.verticalCenter
                    color: "#22FFFFFF"
                    border.color: "#38FFFFFF"
                    Text {
                        id: leaveBtnTxt
                        anchors.centerIn: parent
                        text: qsTr("Salir")
                        color: "#F5F7FF"
                        font.pixelSize: 11
                        font.weight: Font.Bold
                    }
                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.confirmLeave = true
                    }
                }
            }
        }

        // Animated Turn / Status Banner
        Rectangle {
            visible: Boolean(root.duo && root.duo.bannerMessage.length > 0)
            anchors.top: guestHudPill.bottom
            anchors.topMargin: 12
            anchors.horizontalCenter: parent.horizontalCenter
            z: 20
            width: bannerTxt.implicitWidth + 32
            height: 40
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

    // ---- Duo menu (Ctrl+G): frees the mouse and gathers the session actions + shortcuts ----
    component DuoMenuButton: Rectangle {
        id: menuBtn
        property string label: ""
        property color accent: "#24FFFFFF"
        signal activated()
        width: parent ? parent.width : 0
        height: DesktopTokens.px(38)
        radius: DesktopTokens.px(10)
        color: menuBtnArea.containsMouse ? Qt.lighter(menuBtn.accent, 1.3) : menuBtn.accent
        Text {
            anchors.centerIn: parent
            text: menuBtn.label
            color: "#F5F7FF"
            font.family: DesktopTokens.bodyFont
            font.pixelSize: DesktopTokens.px(13)
            font.weight: Font.Bold
        }
        MouseArea {
            id: menuBtnArea
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: menuBtn.activated()
        }
    }

    Rectangle {
        objectName: "duoGuestMenu"
        anchors.fill: parent
        visible: root.showMenu && root.inSession
        z: 70
        color: "#99000000"
        MouseArea {
            anchors.fill: parent
            onClicked: {
                root.showMenu = false
                Qt.callLater(root.restoreVideoFocus)
            }
        }
        Rectangle {
            anchors.centerIn: parent
            width: Math.min(DesktopTokens.px(380), parent.width - DesktopTokens.px(40))
            height: menuCol.implicitHeight + DesktopTokens.px(40)
            radius: DesktopTokens.px(20)
            color: "#161B2E"
            border.width: 1
            border.color: "#24FFFFFF"
            MouseArea { anchors.fill: parent }
            Column {
                id: menuCol
                anchors.centerIn: parent
                width: parent.width - DesktopTokens.px(40)
                spacing: DesktopTokens.px(8)
                Text {
                    text: qsTr("Menú Valkyr Duo")
                    color: "#F5F7FF"
                    font.family: DesktopTokens.displayFont
                    font.pixelSize: DesktopTokens.px(18)
                    font.weight: Font.Black
                }
                DuoMenuButton {
                    label: qsTr("Volver al juego")
                    accent: "#5510B981"
                    onActivated: {
                        root.showMenu = false
                        Qt.callLater(root.restoreVideoFocus)
                    }
                }
                DuoMenuButton {
                    visible: Boolean(root.duo && root.duo.guestHostConnected
                        && root.duo.guestMode === "relay" && !root.duo.guestCanControl)
                    label: root.duo && root.duo.guestPendingRequest ? qsTr("Pidiendo el mando...") : qsTr("Pedir mando")
                    accent: "#5538BDF8"
                    onActivated: if (root.duo && !root.duo.guestPendingRequest) root.duo.guestRequestControl()
                }
                DuoMenuButton {
                    visible: Boolean(root.duo && root.duo.guestHostConnected
                        && root.duo.guestMode === "relay" && root.duo.guestCanControl)
                    label: qsTr("¡Sálvame! (devolver el mando)")
                    accent: "#AAFF3B5C"
                    onActivated: {
                        if (root.duo) root.duo.guestPanicHandoff()
                        root.showMenu = false
                    }
                }
                DuoMenuButton {
                    visible: Boolean(root.duo && root.duo.guestHostConnected)
                    label: qsTr("Dados")
                    accent: "#38FFD166"
                    onActivated: {
                        root.showMenu = false
                        if (root.duo) root.duo.openDice()
                    }
                }
                DuoMenuButton {
                    label: root.showStats ? qsTr("Ocultar estadísticas") : qsTr("Ver estadísticas")
                    onActivated: root.showStats = !root.showStats
                }
                DuoMenuButton {
                    label: qsTr("Salir de la partida")
                    accent: "#33FF3B5C"
                    onActivated: {
                        root.showMenu = false
                        root.confirmLeave = true
                    }
                }
                Text {
                    width: parent.width
                    topPadding: DesktopTokens.px(6)
                    wrapMode: Text.WordWrap
                    color: "#98A2BD"
                    font.family: DesktopTokens.bodyFont
                    font.pixelSize: DesktopTokens.px(11)
                    text: qsTr("%1 menú · %2 soltar / atrapar el mouse · %3 estadísticas")
                        .arg(root.shortcutMenu).arg(root.shortcutPointer).arg(root.shortcutStats)
                        + (root.kbmAllowed ? ""
                            : "\n" + qsTr("El anfitrión no activó «Permitir teclado y ratón»: puedes jugar con mando."))
                }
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
                    qsTr("Modo: %1 · turno: %2").arg(root.duo.guestMode).arg(root.duo.guestTurn),
                    qsTr("Video: %1").arg(root.duo.guestControllerOnly ? qsTr("solo mando")
                        : root.duo.guestHasVideo ? qsTr("recibiendo") : qsTr("esperando")),
                    qsTr("Teclado y ratón: %1").arg(!root.kbmAllowed ? qsTr("no permitido por el anfitrión")
                        : !root.duo.guestCanControl ? qsTr("permitido, esperando tu turno")
                        : videoLoader.item && videoLoader.item.captureActive ? qsTr("activo") : qsTr("haz clic en el video")),
                    qsTr("%1 oculta · %2 menú").arg(root.shortcutStats).arg(root.shortcutMenu)
                ] : []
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

    // ---- Short hint the first time the guest gets keyboard and mouse in a session ----
    Rectangle {
        id: kbmHint
        objectName: "duoGuestKbmHint"
        property bool shown: false
        visible: shown && root.inSession && !root.overlayOpen
        anchors.bottom: parent.bottom
        anchors.bottomMargin: DesktopTokens.px(18)
        anchors.horizontalCenter: parent.horizontalCenter
        z: 55
        width: kbmHintText.implicitWidth + DesktopTokens.px(28)
        height: DesktopTokens.px(34)
        radius: DesktopTokens.px(17)
        color: "#D90C101C"
        border.width: 1
        border.color: root.kbmAllowed ? "#6610B981" : "#88F59E0B"
        Text {
            id: kbmHintText
            anchors.centerIn: parent
            color: "#F5F7FF"
            font.family: DesktopTokens.bodyFont
            font.pixelSize: DesktopTokens.px(12)
            text: root.kbmAllowed
                ? qsTr("Teclado y ratón activos · %1 suelta el mouse · %2 menú · %3 estadísticas")
                    .arg(root.shortcutPointer).arg(root.shortcutMenu).arg(root.shortcutStats)
                : qsTr("El anfitrión no activó «Permitir teclado y ratón» · juega con mando · %1 menú").arg(root.shortcutMenu)
        }
        Timer {
            id: kbmHintTimer
            interval: 7000
            onTriggered: kbmHint.shown = false
        }
        function flash() {
            shown = true
            kbmHintTimer.restart()
        }
    }
    readonly property bool kbmHintKey: Boolean(duo && duo.guestCanControl) && kbmAllowed
    onKbmHintKeyChanged: if (inSession && duo && duo.guestCanControl) kbmHint.flash()
    onInSessionChanged: {
        if (!inSession) {
            showMenu = false
            showStats = false
            pointerLockWanted = true
        }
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
