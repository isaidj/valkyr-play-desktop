import QtQuick
import QtQuick.Shapes
import OpenNOW

// Line icons for the Valkyr Duo actions, drawn in the theme's ink so they read on every theme.
// A name ending in .svg falls back to the shared desktop icon set.
Item {
    id: root
    property string glyph: ""
    property color ink: DesktopTokens.textHigh
    implicitWidth: 18
    implicitHeight: 18

    readonly property var paths: ({
        "dice": "M4.5 2h9A2.5 2.5 0 0 1 16 4.5v9a2.5 2.5 0 0 1-2.5 2.5h-9A2.5 2.5 0 0 1 2 13.5v-9A2.5 2.5 0 0 1 4.5 2z M6.2 6.2h.01 M11.8 6.2h.01 M9 9h.01 M6.2 11.8h.01 M11.8 11.8h.01",
        "laser": "M9 1.5v3.5 M9 13v3.5 M1.5 9H5 M13 9h3.5 M9 5.5a3.5 3.5 0 1 1 0 7a3.5 3.5 0 1 1 0-7z M9 9h.01",
        "swap": "M2.5 6h12 M11.5 3l3 3-3 3 M15.5 12h-12 M6.5 9l-3 3 3 3",
        "request": "M9 15.5V3 M4.5 7.5L9 3l4.5 4.5",
        "rescue": "M9 2.2l7.2 12.6H1.8z M9 7.2v3.6 M9 13.1h.01",
        "copy": "M6.5 6.5h8.5v8.5H6.5z M3 11.5V3h8.5",
        "link": "M7.5 10.5l3-3 M8.6 4.4l1.3-1.3a3 3 0 0 1 4.2 4.2l-1.3 1.3 M9.4 13.6l-1.3 1.3a3 3 0 0 1-4.2-4.2l1.3-1.3",
        "keyboard": "M2 4.5h14v9H2z M5 7.5h.01 M8 7.5h.01 M11 7.5h.01 M13.5 7.5h.01 M5.5 10.5h7",
        "lock": "M4.5 8h9v7.5h-9z M6.5 8V5.5a2.5 2.5 0 0 1 5 0V8",
        "video": "M2 4.5h9.5v9H2z M11.5 7.5l4.5-2.5v8l-4.5-2.5"
    })

    DesktopGlyph {
        anchors.fill: parent
        visible: root.glyph.endsWith(".svg")
        icon: visible ? root.glyph : ""
    }

    Shape {
        anchors.fill: parent
        visible: !root.glyph.endsWith(".svg") && root.paths[root.glyph] !== undefined
        preferredRendererType: Shape.CurveRenderer
        scale: Math.min(width, height) / 18
        transformOrigin: Item.TopLeft
        ShapePath {
            strokeColor: root.ink
            strokeWidth: 1.6
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathSvg { path: root.paths[root.glyph] || "" }
        }
    }
}
