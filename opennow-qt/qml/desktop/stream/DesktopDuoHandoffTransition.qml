import QtQuick
import QtQuick.Controls
import QtQuick.Shapes
import OpenNOW

// Full-screen moment while the original GeForce NOW stream moves between the two Duo
// computers (ShellStore.duoHandoff). Shown on both sides: who it goes to, three live steps,
// then a short result. It only appears while nobody can play anyway (the stream is between
// computers), and fades out on its own once the game is back.
Item {
    id: root
    objectName: "duoHandoffTransition"
    readonly property var handoff: ShellStore.duoHandoff
    readonly property var duo: typeof ValkyrDuo !== "undefined" ? ValkyrDuo : null
    readonly property string phase: handoff ? handoff.phase : ""
    readonly property bool sending: handoff && handoff.direction === "send"
    readonly property bool reclaiming: phase === "reclaiming"
    readonly property bool done: phase === "done"
    readonly property bool failed: phase === "failed"
    readonly property bool working: !done && !failed
    readonly property bool shown: Boolean(handoff && handoff.overlayVisible)
    readonly property string peer: handoff ? handoff.peerLabel : ""
    readonly property color accent: failed ? DesktopTokens.amber : done ? DesktopTokens.mint : Theme.focus
    // Seconds on screen, so a long GeForce NOW resume never looks frozen.
    property int elapsedS: 0

    visible: opacity > 0.01
    opacity: shown ? 1 : 0
    Behavior on opacity {
        NumberAnimation { duration: AppController.reducedMotion ? 0 : 320; easing.type: Easing.OutCubic }
    }
    // Takes the input while visible: nobody should send keys to a stream that is moving.
    enabled: shown

    onShownChanged: {
        if (shown) {
            elapsedS = 0
            Qt.callLater(() => { if (actionButton.visible) actionButton.forceActiveFocus(); else root.forceActiveFocus() })
        }
    }
    onFailedChanged: if (failed) Qt.callLater(() => actionButton.forceActiveFocus())

    Timer {
        interval: 1000
        repeat: true
        running: root.shown && root.working
        onTriggered: root.elapsedS += 1
    }

    Keys.onPressed: event => {
        if ((event.key === Qt.Key_Escape || event.key === Qt.Key_Back) && (root.done || root.failed)) {
            root.handoff.dismiss()
            event.accepted = true
        } else {
            event.accepted = true
        }
    }

    // ---- Backdrop -----------------------------------------------------------------------
    Rectangle {
        anchors.fill: parent
        color: "#F2050709"
    }
    Shape {
        // Soft light in the accent colour behind the scene, breathing while it works.
        id: halo
        width: Math.min(root.width, 980)
        height: width
        anchors.centerIn: scene
        anchors.verticalCenterOffset: -40
        opacity: root.working ? 0.55 + 0.35 * breath.value : 0.7
        preferredRendererType: Shape.CurveRenderer
        ShapePath {
            strokeWidth: -1
            fillGradient: RadialGradient {
                centerX: halo.width / 2; centerY: halo.height / 2
                focalX: centerX; focalY: centerY
                centerRadius: halo.width / 2
                focalRadius: 0
                GradientStop { position: 0.0; color: Qt.rgba(root.accent.r, root.accent.g, root.accent.b, 0.22) }
                GradientStop { position: 0.45; color: Qt.rgba(root.accent.r, root.accent.g, root.accent.b, 0.07) }
                GradientStop { position: 1.0; color: "transparent" }
            }
            PathRectangle { x: 0; y: 0; width: halo.width; height: halo.height }
        }
    }
    QtObject {
        id: breath
        property real value: 0
    }
    SequentialAnimation {
        running: root.shown && root.working && !AppController.reducedMotion
        loops: Animation.Infinite
        NumberAnimation { target: breath; property: "value"; from: 0; to: 1; duration: 1400; easing.type: Easing.InOutSine }
        NumberAnimation { target: breath; property: "value"; from: 1; to: 0; duration: 1400; easing.type: Easing.InOutSine }
    }
    MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons; hoverEnabled: true }

    // ---- Scene ----------------------------------------------------------------------------
    Column {
        id: scene
        anchors.centerIn: parent
        width: Math.min(root.width - 64, 540)
        spacing: 26
        y: root.shown ? 0 : 12

        // Two computers and the stream travelling between them.
        Item {
            id: link
            width: parent.width
            height: 96
            readonly property real leftX: 48
            readonly property real rightX: width - 48
            // The stream leaves "me" when sending (or taking it back moves it to me).
            readonly property bool towardsPeer: root.sending && !root.reclaiming

            Rectangle {
                id: track
                x: link.leftX; width: link.rightX - link.leftX
                anchors.verticalCenter: parent.verticalCenter
                height: 2
                radius: 1
                color: "#26FFFFFF"
            }
            Rectangle {
                // Filled part of the track: how far the switch has come.
                x: link.towardsPeer ? link.leftX : link.rightX - width
                anchors.verticalCenter: parent.verticalCenter
                height: 2
                radius: 1
                width: track.width * (root.done ? 1 : root.failed ? 0 : Math.min(1, (root.handoff ? root.handoff.stepIndex : 0) / 3 + 0.12))
                color: root.accent
                Behavior on width { NumberAnimation { duration: 500; easing.type: Easing.OutCubic } }
                Behavior on color { ColorAnimation { duration: 400 } }
            }
            Repeater {
                // Light pulses running along the track while it works.
                model: 3
                Rectangle {
                    id: pulse
                    required property int index
                    property real t: 0
                    visible: root.working && !AppController.reducedMotion
                    width: 18; height: 4; radius: 2
                    anchors.verticalCenter: parent.verticalCenter
                    x: link.towardsPeer
                        ? link.leftX + t * (track.width - width)
                        : link.rightX - width - t * (track.width - width)
                    opacity: Math.sin(t * Math.PI)
                    color: root.accent
                    NumberAnimation on t {
                        running: pulse.visible && root.shown
                        loops: Animation.Infinite
                        from: 0; to: 1
                        duration: 1500
                        easing.type: Easing.InOutQuad
                    }
                    Component.onCompleted: t = index / 3
                }
            }

            DuoAvatar {
                id: meAvatar
                width: 64; height: 64
                x: link.leftX - width / 2
                anchors.verticalCenter: parent.verticalCenter
                avatarId: root.duo ? root.duo.myAvatar : ""
                fallbackName: qsTr("Tú")
                ringWidth: 3
                // The destination glows; the side the stream leaves stays quiet.
                ringColor: link.towardsPeer ? "#40FFFFFF" : root.accent
                scale: !link.towardsPeer && root.done ? 1.08 : 1
                Behavior on scale { NumberAnimation { duration: 380; easing.type: Easing.OutBack } }
            }
            DuoAvatar {
                id: peerAvatar
                width: 64; height: 64
                x: link.rightX - width / 2
                anchors.verticalCenter: parent.verticalCenter
                avatarId: root.handoff ? root.handoff.peerAvatar : ""
                fallbackName: root.peer
                ringWidth: 3
                ringColor: link.towardsPeer ? root.accent : "#40FFFFFF"
                scale: link.towardsPeer && root.done ? 1.08 : 1
                Behavior on scale { NumberAnimation { duration: 380; easing.type: Easing.OutBack } }
            }
            Text {
                anchors.horizontalCenter: meAvatar.horizontalCenter
                anchors.top: meAvatar.bottom
                anchors.topMargin: 8
                text: qsTr("Tú")
                color: DesktopTokens.textMuted
                font.family: DesktopTokens.bodyFont
                font.pixelSize: 12
            }
            Text {
                anchors.horizontalCenter: peerAvatar.horizontalCenter
                anchors.top: peerAvatar.bottom
                anchors.topMargin: 8
                width: 120
                horizontalAlignment: Text.AlignHCenter
                elide: Text.ElideRight
                text: root.peer
                color: DesktopTokens.textMuted
                font.family: DesktopTokens.bodyFont
                font.pixelSize: 12
            }

            // Result mark in the middle of the track.
            Rectangle {
                anchors.centerIn: parent
                width: 44; height: 44; radius: 22
                color: root.accent
                visible: root.done || root.failed
                scale: visible ? 1 : 0.4
                Behavior on scale { NumberAnimation { duration: 420; easing.type: Easing.OutBack } }
                Text {
                    anchors.centerIn: parent
                    text: root.failed ? "!" : "✓"
                    color: "#0B0D12"
                    font.family: DesktopTokens.bodyFont
                    font.pixelSize: 22
                    font.weight: Font.Black
                }
            }
        }

        Column {
            width: parent.width
            spacing: 8
            Text {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                text: root.failed ? qsTr("No se pudo cambiar la transmisión")
                    : root.done ? (root.handoff.resultMessage || qsTr("Listo"))
                    : root.reclaiming ? qsTr("Retomando tu partida")
                    : root.sending ? qsTr("La transmisión original va a %1").arg(root.peer)
                    : qsTr("Recibiendo la transmisión original")
                color: DesktopTokens.textHigh
                font.family: DesktopTokens.displayFont
                font.pixelSize: 24
                font.weight: Font.DemiBold
            }
            Text {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                text: root.failed ? (root.handoff.resultMessage || "")
                    : root.done ? (root.sending ? qsTr("Te llega su retransmisión; sigues de anfitrión.")
                                                : qsTr("Directo de NVIDIA, sin pasar por otro equipo."))
                    : root.duo && root.duo.streamOwner ? qsTr("Tú sigues siendo el anfitrión")
                    : qsTr("%1 sigue siendo el anfitrión").arg(root.peer)
                color: DesktopTokens.textMuted
                font.family: DesktopTokens.bodyFont
                font.pixelSize: 13
            }
        }

        // Live steps.
        Column {
            id: steps
            width: Math.min(parent.width, 320)
            anchors.horizontalCenter: parent.horizontalCenter
            spacing: 10
            visible: root.working
            readonly property var labels: root.reclaiming
                ? [qsTr("Nadie recibió la partida"), qsTr("Retomándola en tu equipo"), qsTr("Lista para jugar")]
                : root.sending
                    ? [qsTr("%1 encontró tu partida").arg(root.peer), qsTr("NVIDIA conecta su equipo"),
                       qsTr("Te llega su retransmisión")]
                    : [qsTr("Buscando la partida en tu cuenta"), qsTr("Conectando directo con NVIDIA"),
                       qsTr("Abriendo la sala para %1").arg(root.peer)]
            Repeater {
                model: steps.labels
                Row {
                    id: stepRow
                    required property int index
                    required property string modelData
                    readonly property int current: root.handoff ? root.handoff.stepIndex : 0
                    readonly property bool isDone: index < current
                    readonly property bool isActive: index === current
                    spacing: 12
                    opacity: isDone || isActive ? 1 : 0.42
                    Behavior on opacity { NumberAnimation { duration: 260 } }
                    Item {
                        width: 18; height: 18
                        anchors.verticalCenter: parent.verticalCenter
                        Rectangle {
                            anchors.fill: parent
                            radius: 9
                            color: stepRow.isDone ? DesktopTokens.mint : "transparent"
                            border.width: stepRow.isDone ? 0 : 2
                            border.color: stepRow.isActive ? Theme.focus : "#40FFFFFF"
                        }
                        Text {
                            anchors.centerIn: parent
                            visible: stepRow.isDone
                            text: "✓"
                            color: "#0B0D12"
                            font.pixelSize: 11
                            font.weight: Font.Black
                        }
                        Item {
                            // Spinner: a dot orbiting the ring of the step in progress.
                            visible: stepRow.isActive
                            anchors.fill: parent
                            Rectangle {
                                anchors.horizontalCenter: parent.horizontalCenter
                                y: -1
                                width: 6; height: 6; radius: 3
                                color: Theme.focus
                            }
                            RotationAnimation on rotation {
                                running: stepRow.isActive && root.shown && !AppController.reducedMotion
                                loops: Animation.Infinite
                                from: 0; to: 360; duration: 900
                            }
                        }
                    }
                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: stepRow.modelData
                        color: stepRow.isActive ? DesktopTokens.textHigh : DesktopTokens.textBody
                        font.family: DesktopTokens.bodyFont
                        font.pixelSize: 14
                        font.weight: stepRow.isActive ? Font.DemiBold : Font.Normal
                    }
                }
            }
            Text {
                topPadding: 4
                visible: root.elapsedS >= 3
                text: qsTr("%1 s · GeForce NOW está retomando la sesión").arg(root.elapsedS)
                color: DesktopTokens.textFaint
                font.family: DesktopTokens.monoFont
                font.pixelSize: 11
            }
        }

        DuoMenuRow {
            id: actionButton
            width: Math.min(parent.width, 280)
            anchors.horizontalCenter: parent.horizontalCenter
            visible: root.failed || (root.handoff && root.handoff.canReclaimNow && root.phase === "handing")
            tone: root.failed ? "" : "accent"
            glyph: root.failed ? "" : "video"
            title: root.failed ? qsTr("Entendido") : qsTr("Retomar mi partida ahora")
            subtitle: root.failed ? "" : qsTr("%1 tarda en recibirla").arg(root.peer)
            onClicked: root.failed ? root.handoff.dismiss() : root.handoff.reclaimNow()
        }
    }
}
