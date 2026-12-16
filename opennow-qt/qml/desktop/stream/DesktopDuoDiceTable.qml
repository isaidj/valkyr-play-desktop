pragma ComponentBehavior: Bound

import QtQuick
import "DuoDiceSim.js" as Sim

// Valkyr Duo dice ("who plays?") over the stream. The engine's referee (opennow-duo dice.rs) opens
// rounds, relays the other player's throw and decides the result; this item only simulates and draws.
Item {
    id: root
    objectName: "desktopDuoDiceTable"

    readonly property var duo: typeof ValkyrDuo !== "undefined" ? ValkyrDuo : null
    // "host" or "guest": which die this screen throws.
    property string role: duo ? duo.diceRole : ""
    property string hostName: qsTr("Anfitrión")
    property string guestName: qsTr("Invitada")
    signal closed()

    readonly property string other: role === "host" ? "guest" : "host"
    readonly property color hostColor: "#38BDF8"
    readonly property color guestColor: "#FF4D7D"
    readonly property color gold: "#FFD166"

    visible: Boolean(duo && duo.diceOpen && (role === "host" || role === "guest"))
    z: 40

    property int round: 0
    property var dice: ({ host: Sim.makeDie("host", -1), guest: Sim.makeDie("guest", 1) })
    property var tray: Sim.makeTray(5, 3)
    property var cam: Sim.camera(16, 9)
    property var outcome: null      // result/tie event waiting for both dice to land
    property var result: null       // shown result {winner, host, guest, handsTurn}
    property bool tie: false
    property real chargeAt: 0
    property real clock: 0
    property int version: 0         // bumped every tick so bindings re-read the dice

    function nameOf(who) { return who === "host" ? root.hostName : root.guestName }
    function colorOf(who) { return who === "host" ? root.hostColor : root.guestColor }
    function powerOf() { return Math.max(0.2, Math.min(1, (Date.now() - root.chargeAt) / 1300)) }

    function layout() {
        if (width <= 0 || height <= 0)
            return
        root.cam = Sim.camera(width, height)
        root.tray = Sim.fitTray(root.cam, 150, 170)
        for (const who of ["host", "guest"]) {
            const d = root.dice[who]
            if (d.status === "ready")
                Sim.placeAtSide(d, root.tray)
        }
    }
    onWidthChanged: layout()
    onHeightChanged: layout()

    function resetDice() {
        root.result = null
        root.tie = false
        root.outcome = null
        for (const who of ["host", "guest"]) {
            const d = root.dice[who]
            d.status = "ready"; d.kinematic = false; d.value = 0; d.target = 0; d.pop = 0
            d.q = [0, 0, 0, 1]
            Sim.placeAtSide(d, root.tray)
        }
        root.version++
    }

    function press(who) {
        const d = root.dice[who]
        if (d.status !== "ready" || root.result || root.tie || !root.round)
            return
        d.status = "charging"
        d.kinematic = true
        if (who === root.role)
            root.chargeAt = Date.now()
    }

    function launchDie(who, value, power) {
        const d = root.dice[who]
        if (d.status !== "charging" && d.status !== "ready")
            return
        d.p = Sim.handPos(d, root.tray, root.clock, power)
        Sim.launch(d, root.tray, power, Math.floor(Math.random() * 4294967295))
        d.target = value
        d.labels = Sim.labelsFor(Sim.predictTop(d, root.tray), value)
    }

    function release() {
        const d = root.dice[root.role]
        if (d.status !== "charging" || !root.duo)
            return
        const power = powerOf()
        const value = 1 + Math.floor(Math.random() * 6)
        launchDie(root.role, value, power)
        root.duo.diceCommand({ op: "throw", round: root.round, value: value, launch: { power: power } })
    }

    function tryOutcome() {
        const o = root.outcome
        if (!o || root.dice.host.status !== "settled" || root.dice.guest.status !== "settled")
            return
        root.outcome = null
        if (o.action === "tie") {
            root.tie = true
            root.round = o.next
            tieTimer.restart()
            return
        }
        root.result = o
    }

    Timer { id: tieTimer; interval: 1500; onTriggered: root.resetDice() }

    Connections {
        target: root.duo
        ignoreUnknownSignals: true
        function onDiceEvent(ev) {
            switch (ev.action) {
            case "open":
                root.round = ev.round
                root.layout()
                root.resetDice()
                break
            case "throw": {
                if (ev.who !== root.other || ev.round !== root.round)
                    return
                const value = ev.value
                if (!(value >= 1 && value <= 6))
                    return
                const power = ev.launch && ev.launch.power > 0 ? ev.launch.power : 0.6
                root.press(root.other)
                remoteThrow.value = value
                remoteThrow.power = power
                remoteThrow.interval = 280 + power * 420
                remoteThrow.restart()
                break
            }
            case "result":
            case "tie":
                if (ev.round !== root.round)
                    return
                root.outcome = ev
                root.tryOutcome()
                break
            }
        }
    }

    Timer {
        id: remoteThrow
        property int value: 1
        property real power: 0.6
        onTriggered: root.launchDie(root.other, value, power)
    }

    // Physics at a fixed 1/120 s step, drawn at the display rate.
    property real accumulator: 0
    property real lastTick: 0
    Timer {
        interval: 16
        repeat: true
        running: root.visible
        onRunningChanged: root.lastTick = 0
        onTriggered: {
            const now = Date.now() / 1000
            const dt = root.lastTick > 0 ? Math.min(now - root.lastTick, 0.05) : 0.016
            root.lastTick = now
            root.clock += dt
            root.accumulator += dt
            const planes = Sim.planesOf(root.tray)
            for (const who of ["host", "guest"]) {
                const d = root.dice[who]
                if (d.status === "charging") {
                    const power = who === root.role ? root.powerOf() : 0.6
                    d.p = Sim.handPos(d, root.tray, root.clock, power)
                    const spin = 6 + power * 10
                    d.w = [Math.sin(root.clock * 7) * spin, spin, Math.cos(root.clock * 5) * spin]
                    const wl = Math.sqrt(d.w[0] * d.w[0] + d.w[1] * d.w[1] + d.w[2] * d.w[2])
                    const s = Math.sin(wl * dt / 2) / wl
                    const dq = [d.w[0] * s, d.w[1] * s, d.w[2] * s, Math.cos(wl * dt / 2)]
                    const q = d.q
                    d.q = [dq[3] * q[0] + dq[0] * q[3] + dq[1] * q[2] - dq[2] * q[1],
                           dq[3] * q[1] - dq[0] * q[2] + dq[1] * q[3] + dq[2] * q[0],
                           dq[3] * q[2] + dq[0] * q[1] - dq[1] * q[0] + dq[2] * q[3],
                           dq[3] * q[3] - dq[0] * q[0] - dq[1] * q[1] - dq[2] * q[2]]
                }
                d.pop = Math.max(0, (d.pop || 0) - dt * 3)
            }
            while (root.accumulator >= Sim.STEP) {
                root.accumulator -= Sim.STEP
                for (const who of ["host", "guest"]) {
                    const d = root.dice[who]
                    if (d.status === "rolling")
                        Sim.stepBody(d, planes)
                }
                Sim.collideDice(root.dice.host, root.dice.guest)
            }
            for (const who of ["host", "guest"]) {
                const d = root.dice[who]
                if (d.status !== "sleeping")
                    continue
                const top = Sim.topIndex(d.q)
                if (!top.flat) {
                    // Resting on an edge: a small hop, like a real die.
                    d.status = "rolling"; d.sleepFor = 0
                    d.v = [Math.random() * 2 - 1, 2.5, Math.random() * 2 - 1]
                    d.w = [Math.random() * 8 - 4, 0, Math.random() * 8 - 4]
                    continue
                }
                // The prediction missed (the dice bumped): relabel under the landing pop.
                if (d.target && d.labels[top.index] !== d.target)
                    d.labels = Sim.labelsFor(top.index, d.target)
                d.value = d.target || d.labels[top.index]
                d.status = "settled"
                d.pop = 1
                root.tryOutcome()
            }
            root.version++
            table.requestPaint()
        }
    }

    // Dim the game so the dice read clearly.
    Rectangle {
        anchors.fill: parent
        gradient: Gradient {
            GradientStop { position: 0; color: "#9905070D" }
            GradientStop { position: 0.5; color: "#5505070D" }
            GradientStop { position: 1; color: "#B305070D" }
        }
    }
    MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons; onWheel: wheel => wheel.accepted = true }

    Canvas {
        id: table
        anchors.fill: parent
        renderStrategy: Canvas.Cooperative

        function shade(hex, k) {
            const c = Qt.color(hex)
            return Qt.rgba(Math.min(1, c.r * k), Math.min(1, c.g * k), Math.min(1, c.b * k), c.a)
        }

        function drawDie(ctx, d) {
            const cam = root.cam
            const light = [-0.37, 0.84, 0.4]
            const outline = root.colorOf(d.who)
            const pip = d.who === "host" ? "#0C4A6E" : "#9F1239"
            const grow = 1 + 0.12 * (d.pop || 0)
            const faces = []
            for (let i = 0; i < 6; i++) {
                const n = Sim.NORMALS[i]
                const wn = Sim.qrot(d.q, n)
                const center = [d.p[0] + wn[0] * 0.5 * grow, d.p[1] + wn[1] * 0.5 * grow, d.p[2] + wn[2] * 0.5 * grow]
                const toEye = [cam.eye[0] - center[0], cam.eye[1] - center[1], cam.eye[2] - center[2]]
                if (wn[0] * toEye[0] + wn[1] * toEye[1] + wn[2] * toEye[2] <= 0)
                    continue
                const ua = n[0] !== 0 ? [0, 0, n[0]] : n[1] !== 0 ? [1, 0, 0] : [-n[2], 0, 0]
                const va = [n[1] * ua[2] - n[2] * ua[1], n[2] * ua[0] - n[0] * ua[2], n[0] * ua[1] - n[1] * ua[0]]
                const wu = Sim.qrot(d.q, ua), wv = Sim.qrot(d.q, va)
                faces.push({ i: i, wn: wn, center: center, wu: wu, wv: wv })
            }
            for (const f of faces) {
                const pt = (a, b) => Sim.project(cam, [f.center[0] + (f.wu[0] * a + f.wv[0] * b) * grow,
                                                        f.center[1] + (f.wu[1] * a + f.wv[1] * b) * grow,
                                                        f.center[2] + (f.wu[2] * a + f.wv[2] * b) * grow])
                const corners = [pt(-0.5, -0.5), pt(0.5, -0.5), pt(0.5, 0.5), pt(-0.5, 0.5)]
                const lit = f.wn[0] * light[0] + f.wn[1] * light[1] + f.wn[2] * light[2]
                const k = lit > 0.55 ? 1 : lit > 0.15 ? 0.86 : 0.72
                ctx.beginPath()
                ctx.moveTo(corners[0][0], corners[0][1])
                for (let c = 1; c < 4; c++) ctx.lineTo(corners[c][0], corners[c][1])
                ctx.closePath()
                ctx.fillStyle = shade("#FBFAF6", k)
                ctx.fill()
                ctx.lineJoin = "round"
                ctx.lineWidth = 3
                ctx.strokeStyle = "#0B0E17"
                ctx.stroke()
                const value = d.labels[f.i]
                const pips = Sim.PIPS[value]
                const radius = value === 1 ? 0.13 : 0.09
                for (const p of pips) {
                    const a = p[0] - 0.5, b = p[1] - 0.5
                    const c0 = pt(a, b), cu = pt(a + radius, b), cv = pt(a, b + radius)
                    ctx.save()
                    ctx.setTransform(cu[0] - c0[0], cu[1] - c0[1], cv[0] - c0[0], cv[1] - c0[1], c0[0], c0[1])
                    ctx.beginPath()
                    ctx.arc(0, 0, 1, 0, Math.PI * 2)
                    ctx.restore()
                    ctx.fillStyle = shade(pip, k)
                    ctx.fill()
                }
            }
            // Coloured rim on the silhouette so each player recognises their die.
            if (d.status === "charging" || (root.result && root.result.winner === d.who)) {
                const c = Sim.project(cam, d.p)
                const r = Math.abs(Sim.project(cam, [d.p[0] + 0.9, d.p[1], d.p[2]])[0] - c[0])
                ctx.beginPath()
                ctx.arc(c[0], c[1], r * (1 + 0.06 * Math.sin(root.clock * 10)), 0, Math.PI * 2)
                ctx.lineWidth = 4
                ctx.strokeStyle = d.status === "charging" ? outline : root.gold
                ctx.stroke()
            }
        }

        onPaint: {
            const ctx = getContext("2d")
            ctx.reset()
            const cam = root.cam
            if (cam.w <= 1)
                return
            const t = root.tray
            // Tray outline.
            const corners = [[t.minX - 0.5, 0, t.minZ - 0.5], [t.maxX + 0.5, 0, t.minZ - 0.5], [t.maxX + 0.5, 0, t.maxZ + 0.5], [t.minX - 0.5, 0, t.maxZ + 0.5]].map(p => Sim.project(cam, p))
            ctx.beginPath()
            ctx.moveTo(corners[0][0], corners[0][1])
            for (let i = 1; i < 4; i++) ctx.lineTo(corners[i][0], corners[i][1])
            ctx.closePath()
            ctx.fillStyle = "#33101828"
            ctx.fill()
            ctx.lineWidth = 2
            ctx.strokeStyle = "#332A3352"
            ctx.stroke()
            const list = [root.dice.host, root.dice.guest]
            // Shadows, then dice far to near.
            for (const d of list) {
                const c = Sim.project(cam, [d.p[0], 0, d.p[2]])
                const r = Math.abs(Sim.project(cam, [d.p[0] + 0.65, 0, d.p[2]])[0] - c[0])
                const lift = Math.max(0.3, 1 - d.p[1] / 6)
                ctx.save()
                ctx.globalAlpha = 0.45 * lift
                ctx.translate(c[0], c[1])
                ctx.scale(1, 0.55)
                ctx.beginPath()
                ctx.arc(0, 0, r * (1.2 - lift * 0.2), 0, Math.PI * 2)
                ctx.fillStyle = "#000000"
                ctx.fill()
                ctx.restore()
            }
            list.sort((a, b) => Sim.project(cam, b.p)[2] - Sim.project(cam, a.p)[2])
            for (const d of list)
                drawDie(ctx, d)
        }
    }

    // Floating value over each die once it lands.
    Repeater {
        model: ["host", "guest"]
        delegate: Text {
            id: valueLabel
            required property string modelData
            readonly property var die: { root.version; return root.dice[modelData] }
            readonly property var at: { root.version; return Sim.project(root.cam, [die.p[0], die.p[1] + 0.95, die.p[2]]) }
            visible: { root.version; return die.status === "settled" }
            x: at[0] - width / 2
            y: at[1] - height
            text: { root.version; return die.value }
            color: root.colorOf(modelData)
            style: Text.Outline
            styleColor: "#0B0E17"
            font.pixelSize: 44
            font.weight: Font.Black
        }
    }

    // Header and player cards.
    Text {
        anchors.horizontalCenter: parent.horizontalCenter
        y: 18
        text: qsTr("¿A quién le toca?")
        color: "#F4F6FB"
        style: Text.Outline
        styleColor: "#0B0E17"
        font.pixelSize: 32
        font.weight: Font.Black
    }
    Repeater {
        model: ["host", "guest"]
        delegate: Rectangle {
            id: card
            required property string modelData
            readonly property var die: { root.version; return root.dice[modelData] }
            readonly property bool won: Boolean(root.result && root.result.winner === modelData)
            readonly property bool lost: Boolean(root.result && root.result.winner !== modelData)
            x: modelData === "host" ? 16 : root.width - width - 16
            y: 72
            height: 56
            width: cardRow.implicitWidth + 24
            radius: 28
            color: "#99101420"
            opacity: lost ? 0.5 : 1
            scale: won ? 1.06 : 1
            border.width: won ? 3 : 0
            border.color: root.gold
            Behavior on scale { NumberAnimation { duration: 250 } }
            Row {
                id: cardRow
                anchors.centerIn: parent
                spacing: 10
                layoutDirection: card.modelData === "host" ? Qt.LeftToRight : Qt.RightToLeft
                Rectangle {
                    width: 40; height: 40; radius: 20
                    color: root.colorOf(card.modelData)
                    Text {
                        anchors.centerIn: parent
                        text: root.nameOf(card.modelData).charAt(0).toUpperCase()
                        color: "#0B0E17"
                        font.pixelSize: 18
                        font.weight: Font.Black
                    }
                }
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: root.nameOf(card.modelData) + (card.modelData === root.role ? qsTr(" (tú)") : "")
                    color: "#F4F6FB"
                    font.pixelSize: 15
                    font.weight: Font.Bold
                }
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: root.version, card.die.status === "settled" ? card.die.value : card.die.status === "rolling" ? "…" : "—"
                    color: root.colorOf(card.modelData)
                    font.pixelSize: 24
                    font.weight: Font.Black
                }
            }
        }
    }

    // Status banner.
    Column {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 96
        spacing: 4
        Text {
            id: banner
            anchors.horizontalCenter: parent.horizontalCenter
            text: {
                root.version
                if (root.result)
                    return root.result.winner === root.role ? qsTr("¡Te toca a ti!") : qsTr("¡Le toca a %1!").arg(root.nameOf(root.result.winner))
                if (root.tie)
                    return qsTr("¡Empate!")
                const mine = root.dice[root.role], theirs = root.dice[root.other]
                if (mine && mine.status === "ready" && theirs && theirs.status === "ready")
                    return qsTr("Cada uno lanza su dado")
                if (theirs && theirs.status === "ready")
                    return qsTr("Falta %1…").arg(root.nameOf(root.other))
                if (mine && mine.status === "ready")
                    return qsTr("Te falta lanzar")
                return qsTr("Rodando…")
            }
            color: root.result ? root.colorOf(root.result.winner) : root.tie ? root.gold : "#F4F6FB"
            style: Text.Outline
            styleColor: "#0B0E17"
            font.pixelSize: 34
            font.weight: Font.Black
        }
        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: {
                if (root.result) {
                    const r = root.result
                    const line = qsTr("%1 contra %2").arg(r.winner === "host" ? r.host : r.guest).arg(r.winner === "host" ? r.guest : r.host)
                    return r.handsTurn ? line + qsTr(" · el mando pasa a %1").arg(root.nameOf(r.winner)) : line
                }
                if (root.tie)
                    return qsTr("Mismo número: lancen otra vez")
                return qsTr("Mantén presionado para agitar, suelta para lanzar. Gana el número más alto.")
            }
            color: "#9AA3B8"
            font.pixelSize: 14
            font.weight: Font.DemiBold
        }
    }

    // Hold-to-throw button for this screen's die; the other side shows who we wait for.
    Rectangle {
        id: throwButton
        readonly property var die: { root.version; return root.dice[root.role] }
        readonly property bool charging: root.version, Boolean(die && die.status === "charging")
        readonly property bool canThrow: root.version, Boolean(die && (die.status === "ready" || charging) && !root.result && !root.tie && root.round > 0)
        readonly property real power: { root.version; return charging ? root.powerOf() : 0 }
        x: root.role === "host" ? 16 : root.width - width - 16
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 24
        width: Math.max(200, throwText.implicitWidth + 52)
        height: 56
        radius: 28
        opacity: canThrow ? 1 : 0.4
        scale: charging ? 1.06 : 1
        gradient: Gradient {
            orientation: Gradient.Horizontal
            GradientStop { position: 0; color: root.gold }
            GradientStop { position: Math.max(0.001, throwButton.power); color: root.gold }
            GradientStop { position: Math.min(1, throwButton.power + 0.001); color: "#F4F6FB" }
            GradientStop { position: 1; color: "#F4F6FB" }
        }
        Text {
            id: throwText
            anchors.centerIn: parent
            text: root.version, throwButton.charging ? qsTr("¡Suelta!") : throwButton.die && throwButton.die.status === "ready" ? qsTr("Mantén para agitar") : throwButton.die && throwButton.die.status === "rolling" ? qsTr("Rodando…") : qsTr("Listo")
            color: "#0B0E17"
            font.pixelSize: 16
            font.weight: Font.ExtraBold
        }
        MouseArea {
            anchors.fill: parent
            enabled: throwButton.canThrow
            cursorShape: Qt.PointingHandCursor
            onPressed: root.press(root.role)
            onReleased: root.release()
            onCanceled: root.release()
        }
    }
    Rectangle {
        x: root.role === "host" ? root.width - width - 16 : 16
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 30
        height: 44
        width: waitText.implicitWidth + 32
        radius: 22
        color: "#99101420"
        Text {
            id: waitText
            anchors.centerIn: parent
            text: {
                root.version
                const d = root.dice[root.other]
                if (!d) return ""
                return d.status === "ready" ? qsTr("Esperando a %1").arg(root.nameOf(root.other))
                    : d.status === "charging" ? qsTr("Agitando…") : d.status === "rolling" ? qsTr("Rodando…") : qsTr("Listo")
            }
            color: root.colorOf(root.other)
            font.pixelSize: 14
            font.weight: Font.Bold
        }
    }

    Row {
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: 18
        spacing: 8
        Rectangle {
            visible: Boolean(root.result)
            height: 40
            width: againText.implicitWidth + 36
            radius: 20
            color: "#B30B0E17"
            border.color: "#2A3352"
            Text { id: againText; anchors.centerIn: parent; text: qsTr("Otra ronda"); color: "#F4F6FB"; font.pixelSize: 14; font.weight: Font.Bold }
            MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: if (root.duo) root.duo.diceCommand({ op: root.role === "host" ? "open" : "request" })
            }
        }
        Rectangle {
            height: 40
            width: closeText.implicitWidth + 36
            radius: 20
            color: root.result ? root.gold : "#B30B0E17"
            border.color: "#2A3352"
            Text { id: closeText; anchors.centerIn: parent; text: root.result ? qsTr("A jugar") : qsTr("Cerrar"); color: root.result ? "#0B0E17" : "#F4F6FB"; font.pixelSize: 14; font.weight: Font.Bold }
            MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: {
                    if (root.duo) root.duo.diceCommand({ op: "close" })
                    root.closed()
                }
            }
        }
    }
}
