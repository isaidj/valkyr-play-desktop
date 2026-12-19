#include "streaming/ValkyrDuoController.h"

#include "streaming/NativeStreamRuntime.h"

#include <QClipboard>
#include <QDesktopServices>
#include <QGuiApplication>
#include <QJsonArray>
#include <QJsonDocument>
#include <QNetworkAccessManager>
#include <QNetworkReply>
#include <QNetworkRequest>
#include <QDateTime>
#include <QSettings>
#include <QUrl>
#include <QRandomGenerator>
#include <QSysInfo>
#include <QDir>
#include <QFile>
#include <QFileInfo>

#include "diagnostics/DiagnosticsPaths.h"

#include <algorithm>

using namespace Qt::StringLiterals;

namespace {
// Same rule as the relay and the Rust core: avatar ids are short, lowercase [a-z0-9-].
QString sanitizeAvatarId(const QString &raw)
{
    const auto id = raw.trimmed();
    if (id.isEmpty() || id.size() > 32)
        return {};
    for (const QChar c : id) {
        const auto u = c.unicode();
        if (!((u >= 'a' && u <= 'z') || (u >= '0' && u <= '9') || u == '-'))
            return {};
    }
    return id;
}
} // namespace

ValkyrDuoController::ValkyrDuoController(NativeStreamRuntime *runtime, QObject *parent)
    : QObject(parent)
{
    // An unexpected drop (Wi-Fi blip, host app restart) retries the last room for ~30 s.
    m_guestReconnectTimer.setInterval(4000);
    QObject::connect(&m_guestReconnectTimer, &QTimer::timeout, this, [this] {
        if (m_guestUserLeft || m_guestActive || ++m_guestReconnectAttempts > 8) {
            stopGuestReconnect();
            return;
        }
        if (!m_guestConnecting)
            joinGuest(m_lastGuestCode, m_guestControllerOnly);
    });

    m_bannerTimer.setSingleShot(true);
    m_bannerTimer.setInterval(2600);
    QObject::connect(&m_bannerTimer, &QTimer::timeout, this, [this] {
        if (!m_bannerMessage.isEmpty()) {
            m_bannerMessage.clear();
            emit bannerChanged();
        }
    });

    m_requestTimer.setSingleShot(true);
    m_requestTimer.setInterval(12000);
    QObject::connect(&m_requestTimer, &QTimer::timeout, this, [this] {
        if (!m_pendingRequestMessage.isEmpty()) {
            m_pendingRequestMessage.clear();
            emit pendingRequestChanged();
        }
    });

    loadConfig();
    fetchRemoteConfig();
    setRuntime(runtime);
}

void ValkyrDuoController::setRuntime(NativeStreamRuntime *runtime)
{
    if (m_runtime == runtime)
        return;
    if (m_runtime) {
        QObject::disconnect(m_runtime, nullptr, this, nullptr);
    }
    m_runtime = runtime;
    if (m_runtime) {
        QObject::connect(m_runtime, &NativeStreamRuntime::eventReceived,
                         this, &ValkyrDuoController::handleStreamerEvent);
        QObject::connect(m_runtime, &NativeStreamRuntime::responseReceived,
                         this, &ValkyrDuoController::handleStreamerResponse);
        QObject::connect(m_runtime, &NativeStreamRuntime::cursorStateReset, this,
                         [this] { m_lastGameCursor.clear(); });
        // The game's cursor goes to the guest too, so it can draw it and use absolute mouse in
        // menus like a normal stream (the cursor is not part of the video).
        QObject::connect(m_runtime, &NativeStreamRuntime::cursorUpdated, this,
                         [this](const QByteArray &bytes) {
            if (bytes.size() < 2 || bytes.size() > 192 * 1024) return;
            m_lastGameCursor = bytes;
            if (!m_active)
                return;
            sendDuoCommand(QJsonObject{
                {u"action"_s, u"cursor"_s},
                {u"data"_s, QString::fromLatin1(bytes.toBase64())},
            });
        });
    }
}

void ValkyrDuoController::loadConfig()
{
    QSettings settings(u"ValkyrPlay"_s, u"ValkyrDuo"_s);
    // Before remote config, "relayUrl" held whatever was last used; keep it as the offline fallback.
    m_lastRelay = settings.value(u"lastRelay"_s, settings.value(u"relayUrl"_s)).toString().trimmed();
    m_manualRelay = settings.value(u"manualRelay"_s).toString().trimmed();
    m_remoteRelay = settings.value(u"remoteRelay"_s).toString().trimmed();
    recomputeRelay();
    const auto savedName = settings.value(u"hostName"_s).toString().trimmed();
    if (!savedName.isEmpty())
        m_hostName = savedName;
    const auto savedGuestNick = settings.value(u"guestNickname"_s).toString().trimmed();
    if (!savedGuestNick.isEmpty())
        m_guestNickname = savedGuestNick;
    m_hostChar = settings.value(u"hostChar"_s).toString().trimmed();
    m_guestChar = settings.value(u"guestChar"_s).toString().trimmed();
    m_myAvatar = sanitizeAvatarId(settings.value(u"avatar"_s).toString());
    m_lastGuestCode = settings.value(u"lastGuestCode"_s).toString().trimmed();
    m_lastGuestHost = settings.value(u"lastGuestHost"_s).toString().trimmed();
    m_lastGuestAtMs = settings.value(u"lastGuestAtMs"_s).toLongLong();
}

bool ValkyrDuoController::lastGuestFresh() const
{
    constexpr qint64 maxAgeMs = 12LL * 60 * 60 * 1000;
    const auto age = QDateTime::currentMSecsSinceEpoch() - m_lastGuestAtMs;
    return !m_lastGuestCode.isEmpty() && !m_relayUrl.isEmpty() && age >= 0 && age <= maxAgeMs;
}

void ValkyrDuoController::rememberGuestRoom()
{
    if (m_guestRoomCode.isEmpty())
        return;
    m_lastGuestCode = m_guestRoomCode;
    m_lastGuestHost = m_guestHostName;
    m_lastGuestAtMs = QDateTime::currentMSecsSinceEpoch();
    QSettings settings(u"ValkyrPlay"_s, u"ValkyrDuo"_s);
    settings.setValue(u"lastGuestCode"_s, m_lastGuestCode);
    settings.setValue(u"lastGuestHost"_s, m_lastGuestHost);
    settings.setValue(u"lastGuestAtMs"_s, m_lastGuestAtMs);
}

bool ValkyrDuoController::rejoinLastGuest()
{
    if (!lastGuestFresh())
        return false;
    return joinGuest(m_lastGuestCode, m_guestControllerOnly);
}

void ValkyrDuoController::startGuestReconnect()
{
    if (m_guestUserLeft || !lastGuestFresh() || m_guestReconnecting)
        return;
    m_guestReconnecting = true;
    m_guestReconnectAttempts = 0;
    m_guestReconnectTimer.start();
    emit guestStateChanged();
}

void ValkyrDuoController::stopGuestReconnect()
{
    m_guestReconnectTimer.stop();
    if (m_guestReconnecting) {
        m_guestReconnecting = false;
        emit guestStateChanged();
    }
}

void ValkyrDuoController::cancelGuestReconnect()
{
    m_guestUserLeft = true;
    stopGuestReconnect();
    if (m_guestActive || m_guestConnecting)
        leaveGuest();
}

void ValkyrDuoController::saveConfig() const
{
    QSettings settings(u"ValkyrPlay"_s, u"ValkyrDuo"_s);
    settings.setValue(u"relayUrl"_s, m_relayUrl);
    settings.setValue(u"lastRelay"_s, m_lastRelay);
    settings.setValue(u"manualRelay"_s, m_manualRelay);
    settings.setValue(u"remoteRelay"_s, m_remoteRelay);
    settings.setValue(u"hostName"_s, m_hostName);
    settings.setValue(u"guestNickname"_s, m_guestNickname);
    settings.setValue(u"avatar"_s, m_myAvatar);
    settings.setValue(u"hostChar"_s, m_hostChar);
    settings.setValue(u"guestChar"_s, m_guestChar);
}

void ValkyrDuoController::setRelayUrl(const QString &url)
{
    // Only the QML field calls this: what the user types wins; clearing it returns to the remote relay.
    const auto trimmed = url.trimmed();
    if (m_manualRelay == trimmed)
        return;
    m_manualRelay = trimmed;
    const auto before = m_relayUrl;
    recomputeRelay();
    saveConfig();
    if (before != m_relayUrl)
        emit configChanged();
}

void ValkyrDuoController::recomputeRelay()
{
    m_relayUrl = !m_manualRelay.isEmpty() ? m_manualRelay : (!m_remoteRelay.isEmpty() ? m_remoteRelay : m_lastRelay);
}

void ValkyrDuoController::rememberResolvedRelay(const QString &url)
{
    const auto trimmed = url.trimmed();
    if (trimmed.isEmpty() || trimmed == m_lastRelay)
        return;
    m_lastRelay = trimmed;
    const auto before = m_relayUrl;
    recomputeRelay();
    saveConfig();
    if (before != m_relayUrl)
        emit configChanged();
}

void ValkyrDuoController::fetchRemoteConfig()
{
    if (!m_configNet)
        m_configNet = new QNetworkAccessManager(this);
    QNetworkRequest request(QUrl(u"https://raw.githubusercontent.com/isaidj/valkyr-duo-relay/main/client-config.json"_s));
    request.setTransferTimeout(8000);
    auto *reply = m_configNet->get(request);
    QObject::connect(reply, &QNetworkReply::finished, this, [this, reply] {
        reply->deleteLater();
        if (reply->error() != QNetworkReply::NoError)
            return;
        const auto url = QJsonDocument::fromJson(reply->readAll()).object().value(u"relayUrl"_s).toString().trimmed();
        if (!(url.startsWith(u"https://"_s) || url.startsWith(u"http://"_s)) || url == m_remoteRelay)
            return;
        m_remoteRelay = url;
        const auto before = m_relayUrl;
        recomputeRelay();
        saveConfig();
        if (before != m_relayUrl)
            emit configChanged();
    });
}

void ValkyrDuoController::setHostName(const QString &name)
{
    const auto trimmed = name.trimmed();
    const auto effective = trimmed.isEmpty() ? u"Anfitrión"_s : trimmed.left(28);
    if (m_hostName == effective)
        return;
    m_hostName = effective;
    saveConfig();
    emit configChanged();
}

void ValkyrDuoController::setGuestNickname(const QString &name)
{
    const auto trimmed = name.trimmed();
    const auto effective = trimmed.isEmpty() ? u"Invitado"_s : trimmed.left(28);
    if (m_guestNickname == effective)
        return;
    m_guestNickname = effective;
    saveConfig();
    emit configChanged();
}

void ValkyrDuoController::setMyAvatar(const QString &id)
{
    const auto clean = sanitizeAvatarId(id);
    if (m_myAvatar == clean)
        return;
    m_myAvatar = clean;
    saveConfig();
    emit configChanged();
}

void ValkyrDuoController::setLaserMode(bool enabled)
{
    if (m_laserMode == enabled)
        return;
    m_laserMode = enabled;
    emit laserModeChanged();
}

void ValkyrDuoController::toggleLaserMode()
{
    setLaserMode(!m_laserMode);
}

QString ValkyrDuoController::clipboardText() const
{
    if (auto *cb = QGuiApplication::clipboard())
        return cb->text().trimmed();
    return {};
}

bool ValkyrDuoController::sendDuoCommand(const QJsonObject &payload)
{
    if (!m_runtime) {
        setError(u"El motor de streaming no está disponible."_s);
        return false;
    }
    if (!m_runtime->running() && !m_runtime->start()) {
        setError(u"No se pudo iniciar el motor de streaming."_s);
        return false;
    }
    QJsonObject command = payload;
    command.insert(u"type"_s, u"valkyr-duo"_s);
    return m_runtime->send(command);
}

bool ValkyrDuoController::sendGuestCommand(const QJsonObject &payload)
{
    if (!m_runtime) {
        setError(u"El motor de streaming no está disponible."_s);
        return false;
    }
    if (!m_runtime->running() && !m_runtime->start()) {
        setError(u"No se pudo iniciar el motor de streaming."_s);
        return false;
    }
    QJsonObject command = payload;
    command.insert(u"type"_s, u"valkyr-duo-guest"_s);
    return m_runtime->send(command);
}

bool ValkyrDuoController::startHost(const QString &gameTitle, bool useCloudRelay)
{
    setError({});
    m_ownerRoom.clear();
    if (!m_handoffSwap && !m_streamOwner) {
        m_streamOwner = true;
        emit handoffStateChanged();
    }
    const QString effectiveRelay = useCloudRelay ? m_relayUrl : u"lan"_s;
    if (useCloudRelay && effectiveRelay.isEmpty()) {
        setError(u"Configura primero la URL de tu servidor Cloudflare Relay o usa modo Red Local / Tailscale."_s);
        return false;
    }
    QJsonObject cmd{
        {u"action"_s, u"start"_s},
        {u"relayUrl"_s, effectiveRelay},
        {u"hostName"_s, m_hostName},
        {u"hostAvatar"_s, m_myAvatar},
        {u"gameTitle"_s, gameTitle},
        {u"hostChar"_s, m_hostChar},
        {u"guestChar"_s, m_guestChar},
        {u"mode"_s, m_mode},
        {u"videoMode"_s, m_videoMode},
        {u"allowGuestKbMouse"_s, m_allowGuestKbMouse},
    };
    return sendDuoCommand(cmd);
}

bool ValkyrDuoController::stopHost()
{
    setLaserMode(false);
    if (!m_pendingRequestMessage.isEmpty()) {
        m_pendingRequestMessage.clear();
        emit pendingRequestChanged();
    }
    return sendDuoCommand(QJsonObject{{u"action"_s, u"stop"_s}});
}

bool ValkyrDuoController::setMode(const QString &mode)
{
    if (mode != u"relay"_s && mode != u"copilot"_s && mode != u"player2"_s)
        return false;
    m_mode = mode;
    emit stateChanged();
    if (!m_active)
        return true;
    return sendDuoCommand(QJsonObject{
        {u"action"_s, u"set-mode"_s},
        {u"mode"_s, mode},
    });
}

bool ValkyrDuoController::setTurn(const QString &turn)
{
    if (turn != u"host"_s && turn != u"guest"_s)
        return false;
    if (!m_active)
        return false;
    return sendDuoCommand(QJsonObject{
        {u"action"_s, u"set-turn"_s},
        {u"turn"_s, turn},
    });
}

bool ValkyrDuoController::toggleTurn()
{
    return setTurn(m_turn == u"guest"_s ? u"host"_s : u"guest"_s);
}

bool ValkyrDuoController::reclaimControl()
{
    if (!m_active)
        return false;
    showBanner(u"Control recuperado"_s, u"#10B981"_s);
    return setTurn(u"host"_s);
}

bool ValkyrDuoController::setCharacters(const QString &hostChar, const QString &guestChar)
{
    m_hostChar = hostChar.trimmed().left(24);
    m_guestChar = guestChar.trimmed().left(24);
    saveConfig();
    emit stateChanged();
    if (!m_active)
        return true;
    return sendDuoCommand(QJsonObject{
        {u"action"_s, u"set-characters"_s},
        {u"hostChar"_s, m_hostChar},
        {u"guestChar"_s, m_guestChar},
    });
}

bool ValkyrDuoController::setAllowGuestKbMouse(bool allow)
{
    m_allowGuestKbMouse = allow;
    emit stateChanged();
    if (!m_active)
        return true;
    return sendDuoCommand(QJsonObject{
        {u"action"_s, u"set-allow-kb-mouse"_s},
        {u"allow"_s, allow},
    });
}

bool ValkyrDuoController::setAdaptive(bool enabled)
{
    return m_active && sendDuoCommand(QJsonObject{
        {u"action"_s, u"set-adaptive"_s}, {u"enabled"_s, enabled}
    });
}

bool ValkyrDuoController::setVideoMode(const QString &videoMode)
{
    const auto normalized = (videoMode == u"controller_only"_s)
        ? u"controller_only"_s : u"webrtc"_s;
    m_videoMode = normalized;
    emit stateChanged();
    if (!m_active)
        return true;
    return sendDuoCommand(QJsonObject{
        {u"action"_s, u"set-video-mode"_s},
        {u"videoMode"_s, normalized},
    });
}

bool ValkyrDuoController::respondControlRequest(bool accepted)
{
    m_requestTimer.stop();
    if (!m_pendingRequestMessage.isEmpty()) {
        m_pendingRequestMessage.clear();
        emit pendingRequestChanged();
    }
    if (!m_active)
        return false;
    return sendDuoCommand(QJsonObject{
        {u"action"_s, u"respond-request"_s},
        {u"accepted"_s, accepted},
    });
}

bool ValkyrDuoController::sendLaserPing(double x, double y)
{
    if (!m_active)
        return false;
    const double cx = std::clamp(x, 0.0, 1.0);
    const double cy = std::clamp(y, 0.0, 1.0);
    const QString label = m_hostChar.isEmpty() ? m_hostName : m_hostChar;
    emit laserPingReceived(cx, cy, u"#FF3B5C"_s, label, u"host"_s);
    return sendDuoCommand(QJsonObject{
        {u"action"_s, u"laser-ping"_s},
        {u"x"_s, cx},
        {u"y"_s, cy},
        {u"color"_s, u"#FF3B5C"_s},
        {u"label"_s, label},
    });
}

bool ValkyrDuoController::openGuestInBrowser(const QString &roomCode,
                                             const QString &customRelayUrl)
{
    QString code = roomCode.trimmed().toUpper();
    QString base = customRelayUrl.trimmed().isEmpty() ? m_relayUrl : customRelayUrl.trimmed();
    if (base.isEmpty() || code.isEmpty())
        return false;
    while (base.endsWith(u'/'))
        base.chop(1);
    if (!base.startsWith(u"http://"_s) && !base.startsWith(u"https://"_s))
        base.prepend(u"https://"_s);
    return QDesktopServices::openUrl(QUrl(base + u"/join/"_s + code));
}

void ValkyrDuoController::openGuestLobby(const QString &initialCodeOrLink)
{
    setError({});
    if (!initialCodeOrLink.trimmed().isEmpty()) {
        m_guestInitialCode = initialCodeOrLink.trimmed();
    }
    m_guestScreenOpen = true;
    emit guestStateChanged();
}

void ValkyrDuoController::closeGuestLobby()
{
    m_guestUserLeft = true;
    stopGuestReconnect();
    if (m_guestActive || m_guestConnecting) {
        leaveGuest();
    }
    setLaserMode(false);
    if (m_guestScreenOpen) {
        m_guestScreenOpen = false;
        emit guestStateChanged();
    }
}

bool ValkyrDuoController::joinGuest(const QString &codeOrInvite, bool controllerOnly)
{
    const auto trimmed = codeOrInvite.trimmed();
    if (trimmed.isEmpty()) {
        setError(u"Ingresa el código de sala o pega el enlace de invitación."_s);
        return false;
    }
    setError({});
    // Joining a room this side created for a handoff keeps it the owner (also on reconnects);
    // any other room makes it a plain guest.
    const bool ownerRoom = !m_ownerRoom.isEmpty() && trimmed.toUpper().contains(m_ownerRoom);
    if (m_streamOwner != ownerRoom) {
        m_streamOwner = ownerRoom;
        emit handoffStateChanged();
    }
    m_guestScreenOpen = true;
    m_guestConnecting = true;
    m_guestHasVideo = false;
    m_guestPendingRequest = false;
    m_guestControllerOnly = controllerOnly;
    emit guestStateChanged();

    return sendGuestCommand(QJsonObject{
        {u"action"_s, u"join"_s},
        {u"codeOrInvite"_s, trimmed},
        {u"relayUrl"_s, m_relayUrl},
        {u"nickname"_s, ownerRoom ? m_hostName : m_guestNickname},
        {u"avatar"_s, m_myAvatar},
        {u"controllerOnly"_s, controllerOnly},
    });
}

bool ValkyrDuoController::leaveGuest()
{
    setLaserMode(false);
    m_guestPendingRequest = false;
    m_guestConnecting = false;
    m_guestActive = false;
    m_guestHostConnected = false;
    m_guestHasVideo = false;
    m_guestCanControl = false;
    m_guestRttMs = -1;
    emit guestStateChanged();
    emit guestRttChanged();
    return sendGuestCommand(QJsonObject{{u"action"_s, u"leave"_s}});
}

bool ValkyrDuoController::guestRequestControl()
{
    if (!m_guestActive || !m_guestHostConnected)
        return false;
    m_guestPendingRequest = true;
    emit guestStateChanged();
    return sendGuestCommand(QJsonObject{
        {u"action"_s, u"request-control"_s},
        {u"message"_s, u"pide el mando"_s},
    });
}

bool ValkyrDuoController::guestPanicHandoff()
{
    if (!m_guestActive || !m_guestHostConnected)
        return false;
    showBanner(u"Mando devuelto al instante"_s, u"#FF3B5C"_s);
    return sendGuestCommand(QJsonObject{
        {u"action"_s, u"panic-handoff"_s},
        {u"reason"_s, u"salvame"_s},
    });
}

bool ValkyrDuoController::guestSendLaserPing(double x, double y)
{
    if (!m_guestActive)
        return false;
    const double cx = std::clamp(x, 0.0, 1.0);
    const double cy = std::clamp(y, 0.0, 1.0);
    const QString label = m_guestGuestChar.isEmpty() ? m_guestNickname : m_guestGuestChar;
    emit laserPingReceived(cx, cy, u"#38BDF8"_s, label, u"guest"_s);
    return sendGuestCommand(QJsonObject{
        {u"action"_s, u"laser-ping"_s},
        {u"x"_s, cx},
        {u"y"_s, cy},
        {u"color"_s, u"#38BDF8"_s},
        {u"label"_s, label},
    });
}

bool ValkyrDuoController::openDice()
{
    if (m_active && m_guestConnected)
        return diceCommand(QVariantMap{{u"op"_s, u"open"_s}});
    if (m_guestActive && m_guestHostConnected)
        return diceCommand(QVariantMap{{u"op"_s, u"request"_s}});
    return false;
}

bool ValkyrDuoController::diceCommand(const QVariantMap &command)
{
    static const QStringList allowed{u"open"_s, u"request"_s, u"throw"_s, u"close"_s};
    const auto op = command.value(u"op"_s).toString();
    if (!allowed.contains(op))
        return false;
    QJsonObject payload = QJsonObject::fromVariantMap(command);
    payload.insert(u"action"_s, u"dice"_s);
    if (op == u"close"_s)
        hideDiceLocally();
    if (m_active)
        return sendDuoCommand(payload);
    if (m_guestActive)
        return sendGuestCommand(payload);
    return false;
}

void ValkyrDuoController::hideDiceLocally()
{
    setDiceOpen(false, m_diceRole);
}

void ValkyrDuoController::setDiceOpen(bool open, const QString &role)
{
    if (m_diceOpen == open && m_diceRole == role)
        return;
    m_diceOpen = open;
    m_diceRole = role;
    emit diceOpenChanged();
}

void ValkyrDuoController::handleDiceEvent(const QJsonObject &event, const QString &role)
{
    const auto action = event.value(u"action"_s).toString();
    if (action == u"open"_s)
        setDiceOpen(true, role);
    emit diceEvent(event.toVariantMap());
    if (action == u"close"_s)
        setDiceOpen(false, role);
}

void ValkyrDuoController::handleStreamerResponse(const QJsonObject &response)
{
    const auto type = response.value(u"type"_s).toString();
    if (type == u"error"_s) {
        const auto code = response.value(u"code"_s).toString();
        if (code.startsWith(u"valkyr-duo-guest"_s) || code.startsWith(u"invalid-duo-guest"_s)) {
            m_guestConnecting = false;
            m_guestActive = false;
            setError(response.value(u"message"_s).toString());
            emit guestStateChanged();
        } else if (code.startsWith(u"valkyr-duo"_s) || code.startsWith(u"invalid-duo"_s)) {
            setError(response.value(u"message"_s).toString());
        }
        return;
    }
    if (type == u"valkyr-duo-started"_s) {
        setError({});
        const auto data = response.value(u"data"_s).toObject();
        m_active = true;
        m_roomCode = data.value(u"roomCode"_s).toString();
        m_inviteUrl = data.value(u"inviteUrl"_s).toString();
        m_qrRows.clear();
        const auto rows = data.value(u"qrRows"_s).toArray();
        m_qrRows.reserve(rows.size());
        for (const auto &row : rows) {
            m_qrRows.append(row.toString());
        }
        m_transportMode = data.value(u"transportMode"_s).toString(u"lan"_s);
        emit stateChanged();
    } else if (type == u"valkyr-duo-stopped"_s) {
        m_quality.clear();
        m_active = false;
        m_guestConnected = false;
        m_qrRows.clear();
        m_rttMs = -1;
        emit stateChanged();
        emit rttChanged();
    } else if (type == u"valkyr-duo-guest-joined"_s) {
        setError({});
        const auto data = response.value(u"data"_s).toObject();
        m_guestRoomCode = data.value(u"roomCode"_s).toString();
        const auto resolvedRelay = data.value(u"relayUrl"_s).toString().trimmed();
        rememberResolvedRelay(resolvedRelay);
        emit guestStateChanged();
    } else if (type == u"valkyr-duo-guest-left"_s) {
        m_guestConnecting = false;
        m_guestActive = false;
        m_guestHostConnected = false;
        m_guestHasVideo = false;
        m_guestCanControl = false;
        m_guestPendingRequest = false;
        m_guestRttMs = -1;
        emit guestStateChanged();
        emit guestRttChanged();
    }
}

void ValkyrDuoController::handleGuestEvent(const QJsonObject &event)
{
    const auto kind = event.value(u"event"_s).toString();
    if (kind == u"quality"_s) {
        m_guestRate = event.value(u"adapted"_s).toBool() ? event.value(u"kbps"_s).toInt() : 0;
        emit guestHealthChanged();
        return;
    }
    if (kind == u"health"_s) {
        m_guestHealth = event.toVariantMap();
        emit guestHealthChanged();
        return;
    }
    if (kind == u"status"_s) {
        m_guestActive = event.value(u"active"_s).toBool(false);
        m_guestConnecting = event.value(u"connecting"_s).toBool(false);
        m_guestRoomCode = event.value(u"roomCode"_s).toString(m_guestRoomCode);
        const auto resolvedRelay = event.value(u"relayUrl"_s).toString().trimmed();
        rememberResolvedRelay(resolvedRelay);
        m_guestHostConnected = event.value(u"hostConnected"_s).toBool(false);
        if (!m_guestHostConnected && (!m_guestHealth.isEmpty() || m_guestRate)) {
            m_guestRate = 0;
            m_guestHealth.clear();
            emit guestHealthChanged();
        }
        m_guestHostName = event.value(u"hostName"_s).toString(u"Anfitrión"_s);
        m_guestHostAvatar = sanitizeAvatarId(event.value(u"hostAvatar"_s).toString());
        m_guestMode = event.value(u"mode"_s).toString(u"relay"_s);
        m_guestTurn = event.value(u"turn"_s).toString(u"host"_s);
        m_guestHostChar = event.value(u"hostChar"_s).toString();
        m_guestGuestChar = event.value(u"guestChar"_s).toString();
        m_guestGameTitle = event.value(u"gameTitle"_s).toString();
        m_guestControllerOnly = event.value(u"controllerOnly"_s).toBool(false);
        m_guestAllowKbMouse = event.value(u"allowGuestKbMouse"_s).toBool(false);
        m_guestCanControl = event.value(u"canControl"_s).toBool(false);
        m_guestHasVideo = event.value(u"hasVideo"_s).toBool(false);
        m_guestTransportPath = event.value(u"transportPath"_s).toString(u"wss"_s);
        if (!m_guestHostConnected || !m_guestActive) {
            m_sentGuestCaps = false;
            setPeerCanHoldStream(false);
        } else if (!m_sentGuestCaps && m_guestTransportPath == u"p2p"_s) {
            sendHandoffCaps(u"guest"_s);
        }
        if (m_guestActive && m_guestHostConnected) {
            m_guestWasActive = true;
            m_guestUserLeft = false;
            rememberGuestRoom();
            stopGuestReconnect();
        }
        if (m_guestCanControl) {
            m_guestPendingRequest = false;
        }
        if (event.value(u"rttMs"_s).isDouble()) {
            m_guestRttMs = event.value(u"rttMs"_s).toInt(-1);
            emit guestRttChanged();
        } else if (!m_guestHostConnected && m_guestRttMs != -1) {
            m_guestRttMs = -1;
            emit guestRttChanged();
        }
        emit guestStateChanged();
    } else if (kind == u"stream-handoff"_s) {
        const auto data = event.value(u"data"_s).toObject();
        logHandoff(u"receive"_s, data.toVariantMap());
        if (data.value(u"op"_s).toString() == u"caps"_s)
            setPeerCanHoldStream(data.value(u"canHold"_s).toBool(false));
        else
            emit streamHandoffReceived(data.toVariantMap(), u"guest"_s);
    } else if (kind == u"rtt"_s) {
        m_guestRttMs = event.value(u"rttMs"_s).toInt(-1);
        emit guestRttChanged();
    } else if (kind == u"media-ready"_s) {
        if (!m_guestHasVideo) {
            m_guestHasVideo = true;
            emit guestStateChanged();
        }
    } else if (kind == u"banner"_s) {
        showBanner(
            event.value(u"message"_s).toString(),
            event.value(u"accent"_s).toString(u"#10B981"_s));
    } else if (kind == u"request-response"_s) {
        m_guestPendingRequest = false;
        emit guestStateChanged();
        if (event.value(u"accepted"_s).toBool(false)) {
            showBanner(u"Te pasaron el mando"_s, u"#10B981"_s);
        } else {
            showBanner(u"El anfitrión conserva el mando por ahora"_s, u"#F59E0B"_s);
        }
    } else if (kind == u"dice"_s) {
        handleDiceEvent(event, u"guest"_s);
    } else if (kind == u"cursor"_s) {
        const auto bytes = QByteArray::fromBase64(event.value(u"data"_s).toString().toLatin1());
        if (bytes.size() >= 2)
            emit guestCursorReceived(bytes);
    } else if (kind == u"laser-ping"_s) {
        emit laserPingReceived(
            event.value(u"x"_s).toDouble(0.5),
            event.value(u"y"_s).toDouble(0.5),
            event.value(u"color"_s).toString(u"#FF3B5C"_s),
            event.value(u"label"_s).toString(),
            event.value(u"sender"_s).toString(u"host"_s));
    } else if (kind == u"error"_s) {
        m_guestConnecting = false;
        m_guestActive = false;
        m_guestHostConnected = false;
        m_guestHasVideo = false;
        m_guestCanControl = false;
        setError(event.value(u"message"_s).toString());
        if (m_guestWasActive && !m_guestUserLeft)
            startGuestReconnect();
        emit guestStateChanged();
    } else if (kind == u"stopped"_s) {
        hideDiceLocally();
        m_guestConnecting = false;
        m_guestActive = false;
        m_guestHostConnected = false;
        m_guestHasVideo = false;
        m_guestCanControl = false;
        m_guestPendingRequest = false;
        m_guestRttMs = -1;
        setLaserMode(false);
        if (m_guestWasActive && !m_guestUserLeft)
            startGuestReconnect();
        emit guestStateChanged();
        emit guestRttChanged();
    }
}

void ValkyrDuoController::handleStreamerEvent(const QJsonObject &event)
{
    const auto type = event.value(u"type"_s).toString();
    if (type == u"valkyr-duo-guest-event"_s) {
        handleGuestEvent(event);
        return;
    }
    if (type != u"valkyr-duo-event"_s)
        return;

    const auto kind = event.value(u"event"_s).toString();
    if (kind == u"adaptive"_s) {
        m_quality = event.toVariantMap();
        emit stateChanged();
        return;
    }
    if (kind == u"status"_s) {
        const auto prevTurn = m_turn;
        const auto prevConnected = m_guestConnected;
        m_active = event.value(u"active"_s).toBool();
        if (!m_active) m_quality.clear();
        m_roomCode = event.value(u"roomCode"_s).toString();
        m_inviteUrl = event.value(u"inviteUrl"_s).toString();
        m_transportMode = event.value(u"transportMode"_s).toString(u"lan"_s);
        m_transportPath = event.value(u"transportPath"_s).toString(m_transportMode);
        m_guestConnected = event.value(u"guestConnected"_s).toBool();
        m_guestName = event.value(u"guestName"_s).toString();
        m_guestAvatar = sanitizeAvatarId(event.value(u"guestAvatar"_s).toString());
        m_mode = event.value(u"mode"_s).toString(u"relay"_s);
        m_turn = event.value(u"turn"_s).toString(u"host"_s);
        m_hostChar = event.value(u"hostChar"_s).toString();
        m_guestChar = event.value(u"guestChar"_s).toString();
        m_videoMode = event.value(u"videoMode"_s).toString(u"webrtc"_s);
        m_allowGuestKbMouse = event.value(u"allowGuestKbMouse"_s).toBool(m_allowGuestKbMouse);
        if ((!m_active || !m_guestConnected) && m_diceRole == u"host"_s)
            hideDiceLocally();
        if (event.value(u"rttMs"_s).isDouble()) {
            m_rttMs = event.value(u"rttMs"_s).toInt(-1);
            emit rttChanged();
        } else if (!m_guestConnected && m_rttMs != -1) {
            m_rttMs = -1;
            emit rttChanged();
        }
        emit stateChanged();
        if (!m_active || !m_guestConnected) {
            m_sentHostCaps = false;
            setPeerCanHoldStream(false);
        } else if (!m_sentHostCaps && m_transportPath == u"p2p"_s) {
            sendHandoffCaps(u"host"_s);
        }

        if (!prevConnected && m_guestConnected) {
            // Steam or the game may have set the cursor before the room was opened.
            if (!m_lastGameCursor.isEmpty())
                sendDuoCommand(QJsonObject{
                    {u"action"_s, u"cursor"_s},
                    {u"data"_s, QString::fromLatin1(m_lastGameCursor.toBase64())},
                });
            showBanner(u"%1 se unió a Valkyr Duo"_s.arg(
                m_guestName.isEmpty() ? u"Invitado"_s : m_guestName), u"#8B5CF6"_s);
        } else if (prevConnected && !m_guestConnected && m_active) {
            showBanner(u"Invitado desconectado · Control asegurado"_s, u"#F59E0B"_s);
        } else if (m_active && m_mode == u"relay"_s && prevTurn != m_turn) {
            if (m_turn == u"guest"_s) {
                const auto label = m_guestChar.isEmpty()
                    ? (m_guestName.isEmpty() ? u"Invitado"_s : m_guestName) : m_guestChar;
                showBanner(u"Mando cedido a %1"_s.arg(label), u"#38BDF8"_s);
            } else {
                const auto label = m_hostChar.isEmpty() ? m_hostName : m_hostChar;
                showBanner(u"Tu turno · %1"_s.arg(label), u"#10B981"_s);
            }
        }
    } else if (kind == u"rtt"_s) {
        m_rttMs = event.value(u"rttMs"_s).toInt(-1);
        emit rttChanged();
    } else if (kind == u"control-request"_s) {
        const auto name = event.value(u"guestName"_s).toString(u"Invitado"_s);
        if (!m_streamOwner) {
            // We only hold the stream for the owner (it moved here): their request is an order.
            respondControlRequest(true);
            return;
        }
        m_pendingRequestMessage = u"%1 pide el mando"_s.arg(name);
        m_requestTimer.start();
        emit pendingRequestChanged();
    } else if (kind == u"panic-handoff"_s) {
        m_turn = u"host"_s;
        m_pendingRequestMessage.clear();
        m_requestTimer.stop();
        emit pendingRequestChanged();
        emit stateChanged();
        const auto name = event.value(u"guestName"_s).toString(u"Invitado"_s);
        showBanner(u"¡Sálvame! %1 te devolvió el mando al instante"_s.arg(name), u"#FF3B5C"_s);
    } else if (kind == u"stream-handoff"_s) {
        const auto data = event.value(u"data"_s).toObject();
        logHandoff(u"receive"_s, data.toVariantMap());
        if (data.value(u"op"_s).toString() == u"caps"_s)
            setPeerCanHoldStream(data.value(u"canHold"_s).toBool(false));
        else
            emit streamHandoffReceived(data.toVariantMap(), u"host"_s);
    } else if (kind == u"dice"_s) {
        handleDiceEvent(event, u"host"_s);
    } else if (kind == u"laser-ping"_s) {
        emit laserPingReceived(
            event.value(u"x"_s).toDouble(0.5),
            event.value(u"y"_s).toDouble(0.5),
            event.value(u"color"_s).toString(u"#38BDF8"_s),
            event.value(u"label"_s).toString(),
            event.value(u"sender"_s).toString(u"guest"_s));
    }
}

void ValkyrDuoController::showBanner(const QString &message, const QString &accent)
{
    m_bannerMessage = message;
    m_bannerAccent = accent;
    emit bannerChanged();
    m_bannerTimer.start();
}

void ValkyrDuoController::setError(const QString &error)
{
    if (m_lastError == error)
        return;
    m_lastError = error;
    emit errorChanged();
}

// ---- Stream handoff ("pasar la transmisión original") ----------------------------------------

void ValkyrDuoController::setPeerCanHoldStream(bool value)
{
    if (m_peerCanHoldStream == value)
        return;
    m_peerCanHoldStream = value;
    emit handoffStateChanged();
}

void ValkyrDuoController::sendHandoffCaps(const QString &role)
{
    // Only the desktop app can claim a GeForce NOW session today, so every desktop peer says so;
    // the web and Android guests never send caps and the option stays hidden for them.
    QJsonObject cmd{
        {u"action"_s, u"stream-handoff"_s},
        {u"op"_s, u"caps"_s},
        {u"canHold"_s, true},
        {u"platform"_s, QSysInfo::productType()},
    };
    const bool sent = role == u"host"_s ? sendDuoCommand(cmd) : sendGuestCommand(cmd);
    if (role == u"host"_s)
        m_sentHostCaps = sent;
    else
        m_sentGuestCaps = sent;
}

bool ValkyrDuoController::sendStreamHandoff(const QVariantMap &message)
{
    auto cmd = QJsonObject::fromVariantMap(message);
    cmd.insert(u"action"_s, u"stream-handoff"_s);
    // A side is never host and guest at once; the guest check goes first because a host that
    // was just let go of may still read active until its stop event arrives.
    bool sent = false;
    if (m_guestActive)
        sent = sendGuestCommand(cmd);
    else if (m_active)
        sent = sendDuoCommand(cmd);
    QVariantMap fields = message;
    fields.insert(u"sent"_s, sent);
    fields.insert(u"via"_s, m_guestActive ? u"guest"_s : (m_active ? u"host"_s : u"none"_s));
    logHandoff(u"send"_s, fields);
    return sent;
}

QString ValkyrDuoController::newRoomCode() const
{
    static constexpr char alphabet[] = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    QString code;
    for (int i = 0; i < 6; ++i)
        code.append(QChar::fromLatin1(
            alphabet[QRandomGenerator::system()->bounded(int(sizeof(alphabet) - 1))]));
    return code;
}

void ValkyrDuoController::showHandoffBanner(const QString &message, const QString &accent)
{
    showBanner(message, accent.isEmpty() ? u"#38BDF8"_s : accent);
}

bool ValkyrDuoController::startHostForHandoff(const QVariantMap &offer)
{
    const auto offerRelay = offer.value(u"relayUrl"_s).toString().trimmed();
    // Host on the relay the old holder named, so its join finds this room.
    const auto relay = offerRelay.isEmpty() ? m_relayUrl : offerRelay;
    if (relay.isEmpty()) {
        setError(u"Para pasar la transmisión hace falta el relay en la nube."_s);
        return false;
    }
    // Same people, same turn: "host"/"guest" are relative to who hosts, so they flip.
    const auto flip = [](const QString &side) {
        return side == u"guest"_s ? u"host"_s : u"guest"_s;
    };
    const auto mode = offer.value(u"mode"_s).toString();
    if (!mode.isEmpty())
        m_mode = mode;
    m_hostChar = offer.value(u"guestChar"_s).toString();
    m_guestChar = offer.value(u"hostChar"_s).toString();
    m_handoffSwap = true;
    QJsonObject cmd{
        {u"action"_s, u"start"_s},
        {u"relayUrl"_s, relay},
        {u"roomCode"_s, offer.value(u"roomCode"_s).toString()},
        {u"hostName"_s, m_streamOwner ? m_hostName : m_guestNickname},
        {u"hostAvatar"_s, m_myAvatar},
        {u"gameTitle"_s, offer.value(u"gameTitle"_s).toString()},
        {u"hostChar"_s, m_hostChar},
        {u"guestChar"_s, m_guestChar},
        {u"mode"_s, m_mode},
        {u"videoMode"_s, m_videoMode},
        {u"allowGuestKbMouse"_s, true},
    };
    const bool ok = sendDuoCommand(cmd);
    m_handoffSwap = false;
    const auto turn = offer.value(u"turn"_s).toString();
    if (ok && !turn.isEmpty())
        sendDuoCommand(QJsonObject{{u"action"_s, u"set-turn"_s}, {u"turn"_s, flip(turn)}});
    logHandoff(u"host-start"_s, QVariantMap{
        {u"handoffId"_s, offer.value(u"handoffId"_s)},
        {u"roomCode"_s, offer.value(u"roomCode"_s)},
        {u"relay"_s, relay},
        {u"mode"_s, m_mode},
        {u"turn"_s, turn.isEmpty() ? QString() : flip(turn)},
        {u"owner"_s, m_streamOwner},
        {u"ok"_s, ok},
    });
    return ok;
}

bool ValkyrDuoController::joinGuestForHandoff(const QString &roomCode)
{
    m_guestUserLeft = false;
    if (m_streamOwner)
        m_ownerRoom = roomCode.trimmed().toUpper();
    const bool ok = joinGuest(roomCode, false);
    logHandoff(u"guest-join"_s, QVariantMap{
        {u"roomCode"_s, roomCode}, {u"owner"_s, m_streamOwner}, {u"ok"_s, ok}});
    return ok;
}

QString ValkyrDuoController::newHandoffId() const
{
    return QString::number(QRandomGenerator::system()->generate64(), 16).left(10);
}

void ValkyrDuoController::logHandoff(const QString &event, const QVariantMap &fields)
{
    QJsonObject line = QJsonObject::fromVariantMap(fields);
    // Never write what could open the account; session ids are fine (they expire with it).
    for (const auto &key : {u"accessToken"_s, u"idToken"_s, u"token"_s, u"ownerScope"_s})
        line.remove(key);
    line.insert(u"ts"_s, QDateTime::currentDateTimeUtc().toString(Qt::ISODateWithMs));
    line.insert(u"event"_s, event);
    line.insert(u"role"_s, m_active ? u"host"_s : (m_guestActive ? u"guest"_s : u"none"_s));
    line.insert(u"owner"_s, m_streamOwner);
    const auto json = QJsonDocument(line).toJson(QJsonDocument::Compact);
    qInfo("Valkyr Duo handoff: %s", json.constData());

    const auto root = coreDiagnosticsDataRoot();
    if (root.isEmpty())
        return;
    QDir dir(root);
    if (!dir.mkpath(u"diagnostics/duo-sessions"_s))
        return;
    const auto path = dir.filePath(u"diagnostics/duo-sessions/duo-handoff.jsonl"_s);
    // Keep it small: one previous file is enough to look back at a bad switch.
    if (QFileInfo(path).size() > 1024 * 1024) {
        QFile::remove(path + u".1"_s);
        QFile::rename(path, path + u".1"_s);
    }
    QFile file(path);
    if (file.open(QIODevice::Append | QIODevice::Text)) {
        file.write(json);
        file.write("\n");
    }
}
