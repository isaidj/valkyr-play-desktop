#include "streaming/ValkyrDuoController.h"

#include "streaming/NativeStreamRuntime.h"

#include <QDesktopServices>
#include <QSettings>
#include <QUrl>

#include <algorithm>

using namespace Qt::StringLiterals;

ValkyrDuoController::ValkyrDuoController(NativeStreamRuntime *runtime, QObject *parent)
    : QObject(parent)
{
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
    }
}

void ValkyrDuoController::loadConfig()
{
    QSettings settings(u"ValkyrPlay"_s, u"ValkyrDuo"_s);
    m_relayUrl = settings.value(u"relayUrl"_s).toString().trimmed();
    const auto savedName = settings.value(u"hostName"_s).toString().trimmed();
    if (!savedName.isEmpty())
        m_hostName = savedName;
    m_hostChar = settings.value(u"hostChar"_s).toString().trimmed();
    m_guestChar = settings.value(u"guestChar"_s).toString().trimmed();
}

void ValkyrDuoController::saveConfig() const
{
    QSettings settings(u"ValkyrPlay"_s, u"ValkyrDuo"_s);
    settings.setValue(u"relayUrl"_s, m_relayUrl);
    settings.setValue(u"hostName"_s, m_hostName);
    settings.setValue(u"hostChar"_s, m_hostChar);
    settings.setValue(u"guestChar"_s, m_guestChar);
}

void ValkyrDuoController::setRelayUrl(const QString &url)
{
    const auto trimmed = url.trimmed();
    if (m_relayUrl == trimmed)
        return;
    m_relayUrl = trimmed;
    saveConfig();
    emit configChanged();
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

bool ValkyrDuoController::sendDuoCommand(const QJsonObject &payload)
{
    if (!m_runtime) {
        setError(u"El motor de streaming no está disponible."_s);
        return false;
    }
    QJsonObject command = payload;
    command.insert(u"type"_s, u"valkyr-duo"_s);
    return m_runtime->send(command);
}

bool ValkyrDuoController::startHost(const QString &gameTitle, bool useCloudRelay)
{
    setError({});
    const QString effectiveRelay = useCloudRelay ? m_relayUrl : u"lan"_s;
    if (useCloudRelay && effectiveRelay.isEmpty()) {
        setError(u"Configura primero la URL de tu servidor Cloudflare Relay o usa modo Red Local / Tailscale."_s);
        return false;
    }
    QJsonObject cmd{
        {u"action"_s, u"start"_s},
        {u"relayUrl"_s, effectiveRelay},
        {u"hostName"_s, m_hostName},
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
    showBanner(u"🎮 Control recuperado"_s, u"#10B981"_s);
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

void ValkyrDuoController::handleStreamerResponse(const QJsonObject &response)
{
    const auto type = response.value(u"type"_s).toString();
    if (type == u"error"_s) {
        const auto code = response.value(u"code"_s).toString();
        if (code.startsWith(u"valkyr-duo"_s) || code.startsWith(u"invalid-duo"_s)) {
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
        m_transportMode = data.value(u"transportMode"_s).toString(u"lan"_s);
        emit stateChanged();
    } else if (type == u"valkyr-duo-stopped"_s) {
        m_active = false;
        m_guestConnected = false;
        m_rttMs = -1;
        emit stateChanged();
        emit rttChanged();
    }
}

void ValkyrDuoController::handleStreamerEvent(const QJsonObject &event)
{
    if (event.value(u"type"_s).toString() != u"valkyr-duo-event"_s)
        return;

    const auto kind = event.value(u"event"_s).toString();
    if (kind == u"status"_s) {
        const auto prevTurn = m_turn;
        const auto prevConnected = m_guestConnected;
        m_active = event.value(u"active"_s).toBool();
        m_roomCode = event.value(u"roomCode"_s).toString();
        m_inviteUrl = event.value(u"inviteUrl"_s).toString();
        m_transportMode = event.value(u"transportMode"_s).toString(u"lan"_s);
        m_transportPath = event.value(u"transportPath"_s).toString(m_transportMode);
        m_guestConnected = event.value(u"guestConnected"_s).toBool();
        m_guestName = event.value(u"guestName"_s).toString();
        m_mode = event.value(u"mode"_s).toString(u"relay"_s);
        m_turn = event.value(u"turn"_s).toString(u"host"_s);
        m_hostChar = event.value(u"hostChar"_s).toString();
        m_guestChar = event.value(u"guestChar"_s).toString();
        m_videoMode = event.value(u"videoMode"_s).toString(u"webrtc"_s);
        m_allowGuestKbMouse = event.value(u"allowGuestKbMouse"_s).toBool();
        if (event.value(u"rttMs"_s).isDouble()) {
            m_rttMs = event.value(u"rttMs"_s).toInt(-1);
            emit rttChanged();
        } else if (!m_guestConnected && m_rttMs != -1) {
            m_rttMs = -1;
            emit rttChanged();
        }
        emit stateChanged();

        if (!prevConnected && m_guestConnected) {
            showBanner(u"💜 %1 se unió a Valkyr Duo"_s.arg(
                m_guestName.isEmpty() ? u"Invitado"_s : m_guestName), u"#8B5CF6"_s);
        } else if (prevConnected && !m_guestConnected && m_active) {
            showBanner(u"Invitado desconectado · Control asegurado"_s, u"#F59E0B"_s);
        } else if (m_active && m_mode == u"relay"_s && prevTurn != m_turn) {
            if (m_turn == u"guest"_s) {
                const auto label = m_guestChar.isEmpty()
                    ? (m_guestName.isEmpty() ? u"Invitado"_s : m_guestName) : m_guestChar;
                showBanner(u"🔄 Mando cedido a %1"_s.arg(label), u"#38BDF8"_s);
            } else {
                const auto label = m_hostChar.isEmpty() ? m_hostName : m_hostChar;
                showBanner(u"🎮 Tu turno · %1"_s.arg(label), u"#10B981"_s);
            }
        }
    } else if (kind == u"rtt"_s) {
        m_rttMs = event.value(u"rttMs"_s).toInt(-1);
        emit rttChanged();
    } else if (kind == u"control-request"_s) {
        const auto name = event.value(u"guestName"_s).toString(u"Invitado"_s);
        m_pendingRequestMessage = u"✋ %1 pide el mando"_s.arg(name);
        m_requestTimer.start();
        emit pendingRequestChanged();
    } else if (kind == u"panic-handoff"_s) {
        m_turn = u"host"_s;
        m_pendingRequestMessage.clear();
        m_requestTimer.stop();
        emit pendingRequestChanged();
        emit stateChanged();
        const auto name = event.value(u"guestName"_s).toString(u"Invitado"_s);
        showBanner(u"🆘 ¡Sálvame! %1 te devolvió el mando al instante"_s.arg(name), u"#FF3B5C"_s);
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
