import QtQuick
import OpenNOW

// Short Valkyr Duo notice over the game (turns, joins, the host's banners). Same look as the
// stream toasts, top center, gone on its own; it never takes the input.
Item {
    id: root
    objectName: "duoToast"
    property string title: ""
    property string detail: ""
    property color accent: Theme.mediaAccent
    property bool shown: false
    readonly property real maxWidth: parent ? parent.width - 48 : 520
    width: Math.min(maxWidth, titleText.implicitWidth + (detailText.visible ? detailText.implicitWidth + 10 : 0) + 18 + 32)
    height: card.height
    enabled: false
    opacity: shown ? 1 : 0
    visible: opacity > 0
    Behavior on opacity { NumberAnimation { duration: DesktopTokens.motionDuration } }
    Accessible.role: Accessible.AlertMessage
    Accessible.name: detail !== "" ? title + ". " + detail : title

    function show(title, detail, accent, durationMs) {
        root.title = title
        root.detail = detail || ""
        if (accent !== undefined && accent !== null) root.accent = accent
        root.shown = true
        hideTimer.interval = durationMs || 2600
        hideTimer.restart()
    }
    function hide() {
        hideTimer.stop()
        root.shown = false
    }

    Timer { id: hideTimer; onTriggered: root.shown = false }

    Rectangle {
        id: card
        y: root.shown || AppController.reducedMotion ? 0 : -8
        Behavior on y { NumberAnimation { duration: DesktopTokens.motionDuration; easing.type: Easing.OutCubic } }
        width: root.width
        height: 40
        radius: 20
        color: "#E60E1018"
        border.width: 1
        border.color: "#24FFFFFF"
        Row {
            id: row
            anchors.centerIn: parent
            spacing: 10
            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                width: 8; height: 8; radius: 4
                color: root.accent
            }
            Text {
                id: titleText
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, card.width - 32 - 18 - (detailText.visible ? detailText.implicitWidth + 10 : 0))
                text: root.title
                color: Theme.mediaForeground
                font.family: DesktopTokens.bodyFont
                font.pixelSize: 13
                font.weight: Font.Bold
                elide: Text.ElideRight
            }
            Text {
                id: detailText
                anchors.verticalCenter: parent.verticalCenter
                visible: root.detail !== ""
                text: root.detail
                color: Theme.mediaMuted
                font.family: DesktopTokens.bodyFont
                font.pixelSize: 12
                font.weight: Font.DemiBold
            }
        }
    }
}
