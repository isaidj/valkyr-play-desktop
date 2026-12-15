import QtQuick
import OpenNOW

// Valkyr Play: shown in place of pages that need a GeForce NOW session while the
// app is browsed without one (ShellStore.localModeActive).
FocusScope {
    id: root
    objectName: "desktopSignInRequired"
    property string eyebrow: qsTr("MODO SIN SESIÓN")
    property string title: qsTr("Inicia sesión para ver tus juegos")
    property string body: qsTr("Sin sesión puedes ajustar la app, buscar actualizaciones y unirte a un Valkyr Duo como invitado. Para jugar necesitas tu cuenta de GeForce NOW.")
    property bool showSettings: true
    readonly property bool duoAvailable: typeof ValkyrDuo !== "undefined" && ValkyrDuo !== null
    anchors.fill: parent

    component BodyText: Text {
        font.family: DesktopTokens.bodyFont
        font.pixelSize: DesktopTokens.px(13)
        font.weight: Font.Medium
        wrapMode: Text.WordWrap
        lineHeight: DesktopTokens.px(18)
        lineHeightMode: Text.FixedHeight
        height: text.length > 0 ? Math.max(1, lineCount) * lineHeight : 0
    }
    component MonoText: Text {
        font.family: DesktopTokens.monoFont
        font.pixelSize: DesktopTokens.px(10)
        font.weight: Font.Bold
        lineHeight: DesktopTokens.px(12)
        lineHeightMode: Text.FixedHeight
        height: text.length > 0 ? Math.max(1, lineCount) * lineHeight : 0
    }

    function forceFocus() { signInButton.forceActiveFocus() }
    onActiveFocusChanged: if (activeFocus) Qt.callLater(root.forceFocus)

    Rectangle {
        id: card
        anchors.centerIn: parent
        width: Math.min(parent.width - DesktopTokens.px(64), DesktopTokens.px(520))
        height: content.implicitHeight + DesktopTokens.px(64)
        radius: DesktopTokens.px(20)
        color: DesktopTokens.raised
        border.width: 1
        border.color: DesktopTokens.seamSoft

        Column {
            id: content
            x: DesktopTokens.px(32)
            y: DesktopTokens.px(32)
            width: parent.width - DesktopTokens.px(64)
            spacing: DesktopTokens.px(14)

            Rectangle {
                width: DesktopTokens.px(52); height: width
                radius: DesktopTokens.px(16)
                color: DesktopTokens.raisedStrong
                border.width: 1
                border.color: DesktopTokens.seamSoft
                DesktopGlyph {
                    anchors.centerIn: parent
                    width: DesktopTokens.px(24); height: width
                    icon: "desktop-lock.svg"
                }
            }

            MonoText {
                width: parent.width
                text: root.eyebrow
                color: DesktopTokens.amber
                font.letterSpacing: 0.8 * DesktopTokens.uiScale
            }

            BodyText {
                width: parent.width
                text: root.title
                color: DesktopTokens.text
                font.family: DesktopTokens.displayFont
                font.pixelSize: DesktopTokens.px(24)
                font.weight: Font.ExtraBold
                lineHeight: DesktopTokens.px(30)
                wrapMode: Text.WordWrap
            }

            BodyText {
                width: parent.width
                text: root.body
                color: DesktopTokens.textMuted
                font.pixelSize: DesktopTokens.px(13)
                lineHeight: DesktopTokens.px(20)
                wrapMode: Text.WordWrap
            }

            Item { width: 1; height: DesktopTokens.px(4) }

            Flow {
                width: parent.width
                spacing: DesktopTokens.px(10)

                DesktopButton {
                    id: signInButton
                    objectName: "signInRequiredSignInButton"
                    primary: true
                    height: DesktopTokens.px(40)
                    text: qsTr("Iniciar sesión")
                    KeyNavigation.right: duoButton.visible ? duoButton : settingsButton
                    onClicked: ShellStore.requestSignIn()
                }
                DesktopButton {
                    id: duoButton
                    objectName: "signInRequiredDuoButton"
                    visible: root.duoAvailable
                    height: DesktopTokens.px(40)
                    text: qsTr("Unirse a Valkyr Duo")
                    glyph: "desktop-users.svg"
                    KeyNavigation.left: signInButton
                    KeyNavigation.right: settingsButton
                    onClicked: if (root.duoAvailable) ValkyrDuo.openGuestLobby()
                }
                DesktopButton {
                    id: settingsButton
                    objectName: "signInRequiredSettingsButton"
                    visible: root.showSettings
                    height: DesktopTokens.px(40)
                    text: qsTr("Abrir Configuración")
                    glyph: "desktop-nav-settings.svg"
                    KeyNavigation.left: duoButton.visible ? duoButton : signInButton
                    onClicked: AppController.navigate("settings-streaming")
                }
            }
        }
    }
}
