import QtQuick

// Valkyr Duo stream handoff ("pasar la transmisión original").
//
// The person who started Duo stays its owner. The original GeForce NOW stream can move to the
// other computer when both are signed in to the same account, and come back the same way:
//
//   holder (Duo host)                       other side (Duo guest)
//   pass(): offer {sessionId, roomCode} ─▶  discovers the session in its own account
//                                       ◀─  "claiming"
//   detach (cloud game stays alive),        leaves the room, claims the session (RESUME),
//   joins roomCode as guest                 streams it and hosts Duo in roomCode
//
// The guest asks for it back with "request"; the holder then runs pass() towards it.
// If nobody picks the stream up, the old holder claims its own session back after a timeout.
QtObject {
    id: handoff

    required property var shell
    required property var coreClient
    readonly property var duo: typeof ValkyrDuo !== "undefined" ? ValkyrDuo : null

    // Holder side: the offer we sent, until the other side picks it up.
    property var outgoing: null
    // Old holder waiting in the new room for the other side to host.
    property var awaiting: null
    // Receiving side: the offer being claimed, until our own stream is up and hosting.
    property var incoming: null
    property string discoveryRequestId: ""

    readonly property bool busy: outgoing !== null || awaiting !== null || incoming !== null
    readonly property bool suppressRecovery: awaiting !== null
    readonly property bool canPass: duo !== null && duo.active && duo.guestConnected
        && duo.peerCanHoldStream && !busy && shell.activeSession !== null
        && shell.streamerStatus === "streaming" && String(duo.relayUrl || "") !== ""
    readonly property bool canRequest: duo !== null && duo.guestActive && duo.guestHostConnected
        && duo.peerCanHoldStream && !busy && shell.signedIn && shell.activeSession === null

    function peerName(role) {
        if (!duo) return ""
        return role === "host" ? String(duo.guestName || qsTr("tu invitado"))
                               : String(duo.guestHostName || qsTr("el anfitrión"))
    }

    // ---- Holder ---------------------------------------------------------------------------
    function pass() {
        if (!canPass) return false
        const session = shell.activeSession
        const roomCode = duo.newRoomCode()
        const offer = {
            op: "offer",
            sessionId: String(session.sessionId),
            streamingBaseUrl: String(session.streamingBaseUrl || ""),
            serverIp: String(session.serverIp || ""),
            appId: String(session.appId || "0"),
            gameTitle: shell.selectedGame ? String(shell.selectedGame.title || "") : "",
            roomCode: roomCode,
            relayUrl: String(duo.relayUrl || ""),
            mode: String(duo.mode || "relay"),
            turn: String(duo.turn || "host"),
            hostChar: String(duo.hostChar || ""),
            guestChar: String(duo.guestChar || ""),
            toOwner: !duo.streamOwner
        }
        if (!duo.sendStreamHandoff(offer)) return false
        outgoing = {roomCode: roomCode, sessionId: offer.sessionId, sentAtMs: Date.now()}
        duo.showHandoffBanner(qsTr("Pasando la transmisión a %1…").arg(peerName("host")), "#38BDF8")
        offerTimer.restart()
        return true
    }

    function request() {
        if (!canRequest) return false
        if (!duo.sendStreamHandoff({op: "request"})) return false
        duo.showHandoffBanner(qsTr("Pidiendo la transmisión original…"), "#38BDF8")
        return true
    }

    function onPeerClaiming() {
        if (!outgoing) return
        offerTimer.stop()
        const pending = outgoing
        awaiting = {roomCode: pending.roomCode, sessionId: pending.sessionId, sinceMs: Date.now()}
        outgoing = null
        // Let go of the stream (the cloud game stays alive) and wait in the new room.
        shell.detachStreamForDuoHandoff()
        joinTimer.attempts = 0
        joinTimer.restart()
        awaitTimer.restart()
    }

    function giveUpAwaiting(reclaim) {
        const pending = awaiting
        awaiting = null
        joinTimer.stop()
        awaitTimer.stop()
        if (reclaim && pending) {
            if (duo) duo.cancelGuestReconnect()
            beginClaim({sessionId: pending.sessionId, reclaim: true})
        }
    }

    // ---- Receiver -------------------------------------------------------------------------
    function acceptOffer(offer) {
        if (incoming || !shell.signedIn || shell.activeSession || shell.streamBusy) {
            duo.sendStreamHandoff({op: "failed", reason: "busy"})
            return
        }
        beginClaim(offer)
    }

    function beginClaim(offer) {
        incoming = offer
        discoveryRequestId = coreClient.request("session.remote.list", {}, 30000)
        if (discoveryRequestId === "") failIncoming(qsTr("No se pudo buscar la partida."))
    }

    function failIncoming(message) {
        const offer = incoming
        incoming = null
        if (offer && !offer.reclaim && duo && duo.guestActive)
            duo.sendStreamHandoff({op: "failed", reason: "not-found"})
        if (duo) duo.showHandoffBanner(message, "#F59E0B")
    }

    function acceptDiscovery(result) {
        const offer = incoming
        if (!offer) return
        const sessions = result && result.sessions ? result.sessions : []
        const found = sessions.find(s => String(s.sessionId) === String(offer.sessionId))
        if (!found) {
            failIncoming(qsTr("Esa partida no está en tu cuenta de GeForce NOW. Inicia sesión con la misma cuenta en los dos equipos."))
            return
        }
        incoming = Object.assign({}, offer, {session: found})
        if (offer.reclaim) {
            claimNow()
            return
        }
        duo.sendStreamHandoff({op: "claiming"})
        // Give "claiming" a moment to leave before this side drops out of the room.
        claimDelay.restart()
    }

    function claimNow() {
        if (!incoming || !incoming.session) return
        if (duo && !incoming.reclaim) {
            duo.cancelGuestReconnect()
            duo.closeGuestLobby()
        }
        shell.claimSessionForDuoHandoff(incoming.session,
            incoming.reclaim ? qsTr("Retomando tu partida…") : qsTr("Recibiendo la transmisión original…"))
        if (incoming.reclaim) incoming = null
    }

    function onOwnStreamStreaming() {
        if (!incoming || !shell.activeSession
                || String(shell.activeSession.sessionId) !== String(incoming.sessionId)) return
        const offer = incoming
        incoming = null
        if (duo && !duo.startHostForHandoff(offer))
            duo.showHandoffBanner(qsTr("Tienes la transmisión, pero no se pudo abrir la sala Duo."), "#F59E0B")
    }

    // ---- Wiring ---------------------------------------------------------------------------
    property Connections duoConnections: Connections {
        target: handoff.duo
        ignoreUnknownSignals: true
        function onStreamHandoffReceived(message, role) {
            const op = String(message.op || "")
            if (role === "guest" && op === "offer") handoff.acceptOffer(message)
            else if (role === "host" && op === "claiming") handoff.onPeerClaiming()
            else if (role === "host" && op === "request") {
                if (!handoff.pass())
                    handoff.duo.showHandoffBanner(qsTr("Ahora no se puede pasar la transmisión."), "#F59E0B")
            } else if (role === "host" && op === "failed" && handoff.outgoing) {
                handoff.outgoing = null
                offerTimer.stop()
                handoff.duo.showHandoffBanner(message.reason === "not-found"
                    ? qsTr("%1 no tiene tu cuenta de GeForce NOW iniciada.").arg(handoff.peerName("host"))
                    : qsTr("%1 no pudo recibir la transmisión ahora.").arg(handoff.peerName("host")), "#F59E0B")
            }
        }
        function onGuestStateChanged() {
            if (handoff.awaiting && handoff.duo.guestHostConnected && handoff.duo.guestHasVideo)
                handoff.giveUpAwaiting(false)
        }
    }

    property Connections shellConnections: Connections {
        target: handoff.shell
        function onStreamerStatusChanged() {
            if (handoff.shell.streamerStatus === "streaming") handoff.onOwnStreamStreaming()
        }
    }

    property Connections coreConnections: Connections {
        target: handoff.coreClient
        function onResponseReceived(requestId, result) {
            if (requestId === "" || requestId !== handoff.discoveryRequestId) return
            handoff.discoveryRequestId = ""
            handoff.acceptDiscovery(result)
        }
        function onRequestFailed(requestId, code, message) {
            if (requestId === "" || requestId !== handoff.discoveryRequestId) return
            handoff.discoveryRequestId = ""
            handoff.failIncoming(qsTr("No se pudo buscar la partida: %1").arg(message))
        }
    }

    property Timer offerTimer: Timer {
        interval: 20000
        onTriggered: {
            if (!handoff.outgoing) return
            handoff.outgoing = null
            if (handoff.duo)
                handoff.duo.showHandoffBanner(qsTr("%1 no respondió; sigues con la transmisión.").arg(handoff.peerName("host")), "#F59E0B")
        }
    }

    property Timer claimDelay: Timer {
        interval: 400
        onTriggered: handoff.claimNow()
    }

    // The old holder joins the new room as soon as its own runtime has let go of the stream,
    // and keeps rejoining while the other side is still starting its stream.
    property Timer joinTimer: Timer {
        property int attempts: 0
        interval: 3000
        repeat: true
        triggeredOnStart: false
        onTriggered: {
            if (!handoff.awaiting || !handoff.duo) { stop(); return }
            if (handoff.duo.guestActive || handoff.duo.guestConnecting) return
            attempts += 1
            handoff.duo.joinGuestForHandoff(handoff.awaiting.roomCode)
        }
    }

    // Nobody picked the stream up in time: take our own game back.
    property Timer awaitTimer: Timer {
        interval: 90000
        onTriggered: handoff.giveUpAwaiting(true)
    }
}
