import QtQuick

// Valkyr Duo stream handoff ("pasar la transmisión original").
//
// The person who started Duo stays its owner. The original GeForce NOW stream can move to the
// other computer when both are signed in to the same account, and come back the same way:
//
//   holder (Duo host)                       other side (Duo guest)
//   pass(): offer {sessionId, roomCode} ─▶  finds the session in its own account
//                                       ◀─  "claiming", then leaves the room
//   lets go (cloud game stays alive),       claims the session (RESUME), streams it
//   waits in roomCode as guest              and hosts Duo in roomCode
//
// The guest asks for it back with "request"; the holder then runs pass() towards it. If nobody
// picks the stream up, the old holder claims its own game back after a timeout.
//
// `phase` drives the transition screen (DesktopDuoHandoffTransition) on both computers:
//   ""                       nothing in progress
//   "offering"               holder: offer sent, still playing (toast only)
//   "handing"                holder: let go, waiting for the other side's retransmission
//   "finding" / "claiming" / "starting" / "hosting"   receiver steps
//   "reclaiming"             holder: nobody picked it up, taking it back
//   "done" / "failed"        result, shown briefly
QtObject {
    id: handoff

    required property var shell
    required property var coreClient
    readonly property var duo: typeof ValkyrDuo !== "undefined" ? ValkyrDuo : null

    property string phase: ""
    property string direction: ""        // "send" (stream leaves) or "receive" (stream arrives)
    property string peerLabel: ""
    property string peerAvatar: ""
    property string resultMessage: ""
    property string handoffId: ""
    property double phaseStartedMs: 0
    property double startedMs: 0
    readonly property bool overlayVisible: phase !== "" && phase !== "offering"
    readonly property int stepIndex: ({handing: 1, finding: 0, claiming: 1, starting: 1,
        hosting: 2, reclaiming: 1, done: 3})[phase] ?? 0
    // The old holder can stop waiting and take the game back once the wait looks stuck.
    property bool canReclaimNow: false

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

    function log(event, fields) {
        if (!duo) return
        const line = Object.assign({handoffId: handoffId, phase: phase,
            elapsedMs: startedMs > 0 ? Math.round(Date.now() - startedMs) : 0}, fields || {})
        duo.logHandoff(event, line)
    }

    function setPhase(next, fields) {
        if (phase === next) return
        const previous = phase
        const spent = phaseStartedMs > 0 ? Math.round(Date.now() - phaseStartedMs) : 0
        phase = next
        phaseStartedMs = Date.now()
        log("phase", Object.assign({from: previous, previousPhaseMs: spent}, fields || {}))
    }

    function begin(dir, id) {
        direction = dir
        handoffId = id || (duo ? duo.newHandoffId() : String(Date.now()))
        startedMs = Date.now()
        phaseStartedMs = 0
        resultMessage = ""
        canReclaimNow = false
        resultTimer.stop()
    }

    function finish(ok, message) {
        resultMessage = message || ""
        setPhase(ok ? "done" : "failed", {ok: ok, message: message || "",
            totalMs: Math.round(Date.now() - startedMs)})
        canReclaimNow = false
        resultTimer.interval = ok ? 1600 : 5200
        resultTimer.restart()
    }

    function dismiss() {
        resultTimer.stop()
        if (phase === "done" || phase === "failed") {
            phase = ""
            direction = ""
        }
    }

    function guestSideLabel() {
        return duo ? String(duo.guestName || qsTr("tu invitado")) : ""
    }
    function hostSideLabel() {
        return duo ? String(duo.guestHostName || qsTr("el anfitrión")) : ""
    }

    // ---- Holder ---------------------------------------------------------------------------
    function pass() {
        if (!canPass) {
            log("pass-refused", {active: Boolean(duo && duo.active), guestConnected: Boolean(duo && duo.guestConnected),
                peerCanHold: Boolean(duo && duo.peerCanHoldStream), busy: busy,
                streamer: String(shell.streamerStatus), relay: Boolean(duo && duo.relayUrl)})
            return false
        }
        const session = shell.activeSession
        begin("send")
        peerLabel = guestSideLabel()
        peerAvatar = String(duo.guestAvatar || "")
        const roomCode = duo.newRoomCode()
        const offer = {
            op: "offer",
            handoffId: handoffId,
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
            ownerName: duo.streamOwner ? String(duo.hostName || "") : String(duo.guestName || ""),
            toOwner: !duo.streamOwner
        }
        duo.hideDiceLocally()
        if (duo.laserMode) duo.setLaserMode(false)
        if (!duo.sendStreamHandoff(offer)) {
            log("pass-send-failed", {})
            phase = ""
            return false
        }
        outgoing = {roomCode: roomCode, sessionId: offer.sessionId}
        setPhase("offering", {roomCode: roomCode, sessionId: offer.sessionId, mode: offer.mode,
            turn: offer.turn, toOwner: offer.toOwner})
        duo.showHandoffBanner(qsTr("Pasando la transmisión a %1…").arg(peerLabel), "#38BDF8")
        offerTimer.restart()
        return true
    }

    function request() {
        if (!canRequest) {
            log("request-refused", {busy: busy, signedIn: Boolean(shell.signedIn),
                hasSession: shell.activeSession !== null})
            return false
        }
        if (!duo.sendStreamHandoff({op: "request"})) return false
        duo.showHandoffBanner(qsTr("Pidiendo la transmisión original…"), "#38BDF8")
        return true
    }

    function onPeerClaiming(message) {
        if (!outgoing || message.handoffId !== handoffId) {
            log("claiming-ignored", {reason: "no-offer"})
            return
        }
        offerTimer.stop()
        const pending = outgoing
        awaiting = {roomCode: pending.roomCode, sessionId: pending.sessionId}
        outgoing = null
        setPhase("handing", {roomCode: pending.roomCode})
        // The other side leaves this room first; letting go a moment later spares it a
        // "host left" notice. Recovery is already suppressed while `awaiting` is set.
        detachDelay.restart()
    }

    function detachNow() {
        if (!awaiting) return
        const detached = shell.detachStreamForDuoHandoff()
        log("detached", {hadSession: detached})
        joinTimer.attempts = 0
        joinTimer.interval = 1500
        joinTimer.restart()
        awaitTimer.restart()
        reclaimOfferTimer.restart()
    }

    function giveUpAwaiting(reclaim, reason) {
        const pending = awaiting
        awaiting = null
        joinTimer.stop()
        awaitTimer.stop()
        reclaimOfferTimer.stop()
        canReclaimNow = false
        if (!pending) return
        if (!reclaim) {
            finish(true, qsTr("Ahora la partida corre en el equipo de %1").arg(hostSideLabel()))
            return
        }
        log("reclaim", {reason: reason || "timeout"})
        if (duo) {
            duo.cancelGuestReconnect()
            duo.closeGuestLobby()
        }
        setPhase("reclaiming", {})
        beginClaim({handoffId: handoffId, sessionId: pending.sessionId, reclaim: true})
    }

    // ---- Receiver -------------------------------------------------------------------------
    function acceptOffer(offer) {
        if (incoming || awaiting || outgoing || !shell.signedIn || shell.activeSession || shell.streamBusy) {
            log("offer-refused", {offerId: String(offer.handoffId || ""), busy: busy,
                signedIn: Boolean(shell.signedIn), hasSession: shell.activeSession !== null,
                streamBusy: Boolean(shell.streamBusy)})
            duo.sendStreamHandoff({op: "failed", reason: "busy", handoffId: String(offer.handoffId || "")})
            return
        }
        begin("receive", String(offer.handoffId || ""))
        peerLabel = hostSideLabel()
        peerAvatar = String(duo.guestHostAvatar || "")
        setPhase("finding", {roomCode: String(offer.roomCode || ""), sessionId: String(offer.sessionId || ""),
            mode: String(offer.mode || ""), turn: String(offer.turn || ""), toOwner: Boolean(offer.toOwner)})
        beginClaim(offer)
    }

    function beginClaim(offer) {
        incoming = offer
        incomingTimer.restart()
        discoveryRequestId = coreClient.request("session.remote.list", {}, 30000)
        if (discoveryRequestId === "") failIncoming("discovery-not-sent", qsTr("No se pudo buscar la partida."))
    }

    function failIncoming(code, message) {
        const offer = incoming
        incoming = null
        incomingTimer.stop()
        claimDelay.stop()
        log("receive-failed", {code: code, reclaim: Boolean(offer && offer.reclaim)})
        if (offer && !offer.reclaim && duo && duo.guestActive)
            duo.sendStreamHandoff({op: "failed", reason: code === "not-found" ? "not-found" : "error",
                handoffId: String(offer.handoffId || "")})
        finish(false, message)
    }

    function acceptDiscovery(result) {
        const offer = incoming
        if (!offer) return
        const sessions = result && result.sessions ? result.sessions : []
        const found = sessions.find(s => String(s.sessionId) === String(offer.sessionId))
        log("discovered", {sessions: sessions.length, found: Boolean(found),
            status: found ? Number(found.status) : -1})
        if (!found) {
            failIncoming("not-found", offer.reclaim
                ? qsTr("Tu partida ya no aparece en GeForce NOW.")
                : qsTr("Esa partida no está en tu cuenta de GeForce NOW. Inicia sesión con la misma cuenta en los dos equipos."))
            return
        }
        incoming = Object.assign({}, offer, {session: found})
        if (offer.reclaim) {
            claimNow()
            return
        }
        duo.sendStreamHandoff({op: "claiming", handoffId: handoffId})
        // Give "claiming" a moment to leave before this side drops out of the room.
        claimDelay.restart()
    }

    function claimNow() {
        if (!incoming || !incoming.session) return
        if (duo && !incoming.reclaim) {
            duo.cancelGuestReconnect()
            duo.closeGuestLobby()
        }
        const ok = shell.claimSessionForDuoHandoff(incoming.session,
            incoming.reclaim ? qsTr("Retomando tu partida…") : qsTr("Recibiendo la transmisión original…"))
        log("claim", {ok: ok})
        if (!ok) {
            failIncoming("claim-not-sent", qsTr("No se pudo pedir la partida a GeForce NOW."))
            return
        }
        if (!incoming.reclaim) setPhase("claiming", {})
    }

    function onOwnStreamStreaming() {
        if (!incoming || !shell.activeSession
                || String(shell.activeSession.sessionId) !== String(incoming.sessionId)) return
        const offer = incoming
        incoming = null
        incomingTimer.stop()
        if (offer.reclaim) {
            finish(true, qsTr("La partida volvió a tu equipo"))
            return
        }
        if (!duo || !duo.startHostForHandoff(offer)) {
            finish(false, qsTr("Tienes la transmisión, pero no se pudo abrir la sala Duo."))
            return
        }
        setPhase("hosting", {})
        hostWaitTimer.restart()
    }

    function onOwnStreamFailed(state) {
        if (!incoming || !incoming.session) return
        failIncoming("stream-" + state, incoming.reclaim
            ? qsTr("No se pudo retomar tu partida. Vuelve a intentarlo desde Inicio.")
            : qsTr("GeForce NOW no dejó retomar la partida aquí. %1 la recuperará en menos de un minuto.").arg(peerLabel))
    }

    function reclaimNow() {
        if (awaiting) giveUpAwaiting(true, "user")
    }

    // ---- Wiring ---------------------------------------------------------------------------
    property Connections duoConnections: Connections {
        target: handoff.duo
        ignoreUnknownSignals: true
        function onStreamHandoffReceived(message, role) {
            const op = String(message.op || "")
            if (role === "guest" && op === "offer") handoff.acceptOffer(message)
            else if (role === "host" && op === "claiming") handoff.onPeerClaiming(message)
            else if (role === "host" && op === "request") {
                if (handoff.duo.streamOwner || !handoff.pass())
                    handoff.duo.showHandoffBanner(qsTr("Ahora no se puede pasar la transmisión."), "#F59E0B")
            } else if (role === "host" && op === "failed" && handoff.outgoing
                       && message.handoffId === handoff.handoffId) {
                handoff.outgoing = null
                offerTimer.stop()
                handoff.phase = ""
                handoff.log("peer-failed", {reason: String(message.reason || "")})
                handoff.duo.showHandoffBanner(message.reason === "not-found"
                    ? qsTr("%1 no tiene tu cuenta de GeForce NOW iniciada.").arg(handoff.peerLabel)
                    : qsTr("%1 no pudo recibir la transmisión ahora.").arg(handoff.peerLabel), "#F59E0B")
            }
        }
        function onGuestStateChanged() {
            if (!handoff.awaiting) return
            if (handoff.duo.guestHostConnected && handoff.phase === "handing" && !handoff.peerConnectedLogged) {
                handoff.peerConnectedLogged = true
                handoff.log("peer-hosting", {})
            }
            if (handoff.duo.guestHostConnected && handoff.duo.guestHasVideo)
                handoff.giveUpAwaiting(false)
        }
        function onStateChanged() {
            if (handoff.phase === "hosting" && handoff.duo.guestConnected) {
                hostWaitTimer.stop()
                handoff.finish(true, qsTr("Transmisión directa de NVIDIA en tu equipo"))
            }
        }
    }
    property bool peerConnectedLogged: false
    onPhaseChanged: if (phase === "handing") peerConnectedLogged = false

    property Connections shellConnections: Connections {
        target: handoff.shell
        function onStreamerStatusChanged() {
            if (handoff.incoming || handoff.awaiting)
                handoff.log("streamer-status", {status: String(handoff.shell.streamerStatus)})
            if (handoff.shell.streamerStatus === "streaming") handoff.onOwnStreamStreaming()
        }
        function onStreamStateChanged() {
            const state = String(handoff.shell.streamState || "")
            if (handoff.incoming) handoff.log("stream-state", {state: state})
            if (state === "conflict" || state === "error" || state === "failed")
                handoff.onOwnStreamFailed(state)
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
            handoff.log("discovery-failed", {code: String(code), message: String(message)})
            handoff.failIncoming("discovery-failed", qsTr("No se pudo buscar la partida: %1").arg(message))
        }
    }

    property Timer offerTimer: Timer {
        interval: 20000
        onTriggered: {
            if (!handoff.outgoing) return
            handoff.outgoing = null
            handoff.phase = ""
            handoff.log("offer-timeout", {})
            if (handoff.duo)
                handoff.duo.showHandoffBanner(qsTr("%1 no respondió; sigues con la transmisión.").arg(handoff.peerLabel), "#F59E0B")
        }
    }

    property Timer claimDelay: Timer {
        interval: 400
        onTriggered: handoff.claimNow()
    }

    property Timer detachDelay: Timer {
        interval: 700
        onTriggered: handoff.detachNow()
    }

    // The old holder joins the new room once its own runtime has let go of the stream, and
    // rejoins if that connection drops while the other side is still starting its stream.
    property Timer joinTimer: Timer {
        property int attempts: 0
        interval: 1500
        repeat: true
        onTriggered: {
            interval = 3000
            if (!handoff.awaiting || !handoff.duo) { stop(); return }
            if (handoff.duo.guestActive || handoff.duo.guestConnecting) return
            attempts += 1
            handoff.log("join-attempt", {attempt: attempts})
            handoff.duo.joinGuestForHandoff(handoff.awaiting.roomCode)
        }
    }

    property Timer reclaimOfferTimer: Timer {
        interval: 25000
        onTriggered: if (handoff.awaiting) handoff.canReclaimNow = true
    }

    // Nobody picked the stream up in time: take our own game back.
    property Timer awaitTimer: Timer {
        interval: 60000
        onTriggered: handoff.giveUpAwaiting(true, "timeout")
    }

    // Receiver safety net: a claim that never ends in a stream must not leave `busy` stuck.
    property Timer incomingTimer: Timer {
        interval: 120000
        onTriggered: if (handoff.incoming) handoff.failIncoming("timeout",
            qsTr("La partida tardó demasiado en llegar."))
    }

    // We host now; the old holder normally joins within seconds. Close the screen anyway.
    property Timer hostWaitTimer: Timer {
        interval: 30000
        onTriggered: if (handoff.phase === "hosting") {
            handoff.log("peer-join-timeout", {})
            handoff.finish(true, qsTr("Tienes la transmisión directa; %1 aún no entra a la sala").arg(handoff.peerLabel))
        }
    }

    property Timer resultTimer: Timer {
        onTriggered: handoff.dismiss()
    }
}
