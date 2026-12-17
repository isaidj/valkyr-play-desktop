import QtQuick
import QtQuick.Controls
import OpenNOW

// One Valkyr Duo action in a menu: same shape and theme colours as the stream menu rows, so it
// reads on light and dark themes alike, and it takes keyboard and controller focus.
DesktopStreamDrawerButton {
    id: row
    property string title: ""
    property string subtitle: ""
    property string glyph: ""
    property string detail: ""
    property color detailColor: DesktopTokens.textMuted
    property string shortcutText: ""
    // "accent": the row the menu wants you to press (theme accent tint). "danger": leaving.
    property string tone: ""
    property bool switchVisible: false
    property bool switchOn: false
    // Rows sharing a navRow sit side by side: left/right move between them, up/down leave the row.
    property string navRow: ""
    readonly property color tint: tone === "accent" ? Theme.focus
        : tone === "danger" ? (Theme.lightMode ? "#B42318" : DesktopTokens.danger) : DesktopTokens.textHigh
    width: parent ? parent.width : 0
    height: subtitle !== "" ? 58 : 48
    text: title
    Accessible.checkable: switchVisible
    Accessible.checked: switchOn
    fill: tone === "" ? DesktopTokens.raised : Qt.rgba(tint.r, tint.g, tint.b, Theme.lightMode ? 0.10 : 0.14)
    hoverFill: tone === "" ? DesktopTokens.raisedStrong : Qt.rgba(tint.r, tint.g, tint.b, Theme.lightMode ? 0.18 : 0.24)
    edge: tone === "" ? DesktopTokens.seamSoft : Qt.rgba(tint.r, tint.g, tint.b, 0.42)

    Rectangle {
        id: iconWell
        visible: row.glyph !== ""
        x: 12; anchors.verticalCenter: parent.verticalCenter
        width: 30; height: 30; radius: 8
        color: row.tone === "" ? DesktopTokens.raised : Qt.rgba(row.tint.r, row.tint.g, row.tint.b, 0.16)
        DuoActionGlyph {
            anchors.centerIn: parent
            width: 16; height: 16
            glyph: row.glyph
            ink: row.tone === "" ? DesktopTokens.textHigh : row.tint
        }
    }
    Column {
        x: iconWell.visible ? 54 : 16
        anchors.verticalCenter: parent.verticalCenter
        width: parent.width - x - trailing.width - 26
        spacing: 2
        Text {
            width: parent.width
            text: row.title
            color: row.tone === "danger" ? row.tint : DesktopTokens.textHigh
            font.family: DesktopTokens.bodyFont; font.pixelSize: 13; font.weight: Font.Bold
            elide: Text.ElideRight
        }
        Text {
            width: parent.width
            visible: row.subtitle !== ""
            text: row.subtitle
            color: DesktopTokens.textMuted
            font.family: DesktopTokens.bodyFont; font.pixelSize: 11; font.weight: Font.DemiBold
            elide: Text.ElideRight
        }
    }
    Row {
        id: trailing
        anchors.right: parent.right; anchors.rightMargin: 14
        anchors.verticalCenter: parent.verticalCenter
        spacing: 8
        Text {
            anchors.verticalCenter: parent.verticalCenter
            visible: row.detail !== ""
            text: row.detail
            color: row.detailColor
            font.family: DesktopTokens.monoFont; font.pixelSize: 9
            font.weight: Font.Bold; font.letterSpacing: 0.8
        }
        KeyboardGlyph {
            anchors.verticalCenter: parent.verticalCenter
            visible: row.shortcutText !== "" && AppController.inputMode !== "controller"
            shortcut: row.shortcutText
            keySize: 18
            ink: DesktopTokens.textMuted
        }
        DesktopSettingsToggle {
            anchors.verticalCenter: parent.verticalCenter
            visible: row.switchVisible
            scale: 0.8
            focusPolicy: Qt.NoFocus
            checked: row.switchOn
            onValueChangedByUser: row.clicked()
        }
    }
}
