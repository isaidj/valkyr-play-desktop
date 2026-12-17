import QtQuick
import QtQuick.Shapes
import OpenNOW

// Turn feedback for Valkyr Duo without any button over the game: when the turn changes two
// beams run along the screen edge from the top center and meet at the bottom, in the colour of
// whoever plays now. While the other person has the controls a barely visible border stays.
Item {
    id: root
    objectName: "duoEdgeGlow"
    property color restColor: "#E6EAF5"
    // Faint border kept while it is the other person's turn (you are watching).
    property bool resting: false
    property color sweepColor: Theme.mediaAccent
    property real progress: 0
    readonly property real stroke: 3
    readonly property real halfLength: Math.max(1, width + height)
    readonly property real beam: Math.max(80, halfLength * 0.34)
    enabled: false

    function sweep(color) {
        root.sweepColor = color
        sweepAnimation.stop()
        if (AppController.reducedMotion) {
            flash.restart()
            return
        }
        sweepAnimation.start()
    }

    Rectangle {
        anchors.fill: parent
        color: "transparent"
        border.width: 2
        border.color: root.restColor
        opacity: root.resting ? 0.22 : 0
        Behavior on opacity { NumberAnimation { duration: DesktopTokens.revealDuration } }
    }

    // Reduced motion: a short fade of the whole border instead of the moving beams.
    Rectangle {
        id: flashBorder
        anchors.fill: parent
        color: "transparent"
        border.width: 3
        border.color: root.sweepColor
        opacity: 0
        SequentialAnimation {
            id: flash
            NumberAnimation { target: flashBorder; property: "opacity"; to: 0.85; duration: 120 }
            PauseAnimation { duration: 500 }
            NumberAnimation { target: flashBorder; property: "opacity"; to: 0; duration: 400 }
        }
    }

    // Soft light pooled at the bottom center where the beams meet, like a reflection on the bezel:
    // a radial glow flattened into a wide ellipse.
    Shape {
        id: bloom
        property real spread: 0
        readonly property real span: Math.min(root.width * 0.55, 720) * (0.45 + 0.55 * spread)
        x: (root.width - span) / 2
        y: root.height - span / 2
        width: span
        height: span / 2
        opacity: 0
        visible: opacity > 0
        transform: Scale { origin.y: bloom.height; yScale: 0.16 }
        ShapePath {
            strokeColor: "transparent"
            fillGradient: RadialGradient {
                centerX: bloom.width / 2; centerY: bloom.height
                focalX: centerX; focalY: centerY
                centerRadius: bloom.width / 2
                GradientStop { position: 0; color: Qt.rgba(root.sweepColor.r, root.sweepColor.g, root.sweepColor.b, 0.55) }
                GradientStop { position: 0.45; color: Qt.rgba(root.sweepColor.r, root.sweepColor.g, root.sweepColor.b, 0.18) }
                GradientStop { position: 1; color: "transparent" }
            }
            startX: 0; startY: 0
            PathLine { x: bloom.width; y: 0 }
            PathLine { x: bloom.width; y: bloom.height }
            PathLine { x: 0; y: bloom.height }
            PathLine { x: 0; y: 0 }
        }
    }

    SequentialAnimation {
        id: sweepAnimation
        PropertyAction { target: beams; property: "opacity"; value: 0.8 }
        ParallelAnimation {
            NumberAnimation {
                target: root; property: "progress"; from: 0; to: 1
                duration: 1600; easing.type: Easing.InOutCubic
            }
            // Where the two beams meet (bottom center) the light settles in a soft bloom.
            SequentialAnimation {
                PauseAnimation { duration: 960 }
                ParallelAnimation {
                    NumberAnimation { target: bloom; property: "opacity"; from: 0; to: 0.55; duration: 260; easing.type: Easing.OutCubic }
                    NumberAnimation { target: bloom; property: "spread"; from: 0.2; to: 1; duration: 900; easing.type: Easing.OutCubic }
                }
                NumberAnimation { target: bloom; property: "opacity"; to: 0; duration: 640; easing.type: Easing.InOutQuad }
            }
        }
        NumberAnimation { target: beams; property: "opacity"; to: 0; duration: 220 }
        PropertyAction { target: root; property: "progress"; value: 0 }
    }

    // dashOffset is in stroke-width units. The dash [beam, huge gap] travels from before the path
    // start (hidden) to past its end (hidden), so each beam enters at the top and leaves at the
    // bottom.
    component Beam: ShapePath {
        property real lineWidth: 3
        property real alpha: 1
        property color tint: "white"
        property real beamLength: 80
        property real pathLength: 1
        property real travel: 0
        strokeWidth: lineWidth
        strokeColor: Qt.rgba(tint.r, tint.g, tint.b, alpha)
        fillColor: "transparent"
        capStyle: ShapePath.RoundCap
        joinStyle: ShapePath.RoundJoin
        strokeStyle: ShapePath.DashLine
        dashPattern: [beamLength / lineWidth, (pathLength * 8) / lineWidth]
        dashOffset: (beamLength - travel * (pathLength + beamLength)) / lineWidth
    }

    Shape {
        id: beams
        anchors.fill: parent
        opacity: 0
        visible: opacity > 0
        preferredRendererType: Shape.CurveRenderer
        readonly property real i: root.stroke / 2
        // Soft halo under each beam, then the beam itself; one path per direction.
        Beam {
            lineWidth: 10; alpha: 0.10
            tint: root.sweepColor; beamLength: root.beam; pathLength: root.halfLength; travel: root.progress
            PathSvg { path: "M %1 %2 L %3 %2 L %3 %4 L %1 %4".arg(root.width / 2).arg(beams.i).arg(root.width - beams.i).arg(root.height - beams.i) }
        }
        Beam {
            lineWidth: 10; alpha: 0.10
            tint: root.sweepColor; beamLength: root.beam; pathLength: root.halfLength; travel: root.progress
            PathSvg { path: "M %1 %2 L %3 %2 L %3 %4 L %1 %4".arg(root.width / 2).arg(beams.i).arg(beams.i).arg(root.height - beams.i) }
        }
        Beam {
            lineWidth: root.stroke
            tint: root.sweepColor; beamLength: root.beam; pathLength: root.halfLength; travel: root.progress
            PathSvg { path: "M %1 %2 L %3 %2 L %3 %4 L %1 %4".arg(root.width / 2).arg(beams.i).arg(root.width - beams.i).arg(root.height - beams.i) }
        }
        Beam {
            lineWidth: root.stroke
            tint: root.sweepColor; beamLength: root.beam; pathLength: root.halfLength; travel: root.progress
            PathSvg { path: "M %1 %2 L %3 %2 L %3 %4 L %1 %4".arg(root.width / 2).arg(beams.i).arg(beams.i).arg(root.height - beams.i) }
        }
    }
}
