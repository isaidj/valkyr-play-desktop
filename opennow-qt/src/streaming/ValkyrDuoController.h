#pragma once

#include <QJsonObject>
#include <QObject>
#include <QPointer>
#include <QString>
#include <QStringList>
#include <QNetworkAccessManager>
#include <QTimer>
#include <QVariantMap>

class NativeStreamRuntime;

class ValkyrDuoController final : public QObject
{
    Q_OBJECT
    // Host session state
    Q_PROPERTY(bool active READ active NOTIFY stateChanged)
    Q_PROPERTY(QString roomCode READ roomCode NOTIFY stateChanged)
    Q_PROPERTY(QString inviteUrl READ inviteUrl NOTIFY stateChanged)
    Q_PROPERTY(QStringList qrRows READ qrRows NOTIFY stateChanged)
    Q_PROPERTY(QString transportMode READ transportMode NOTIFY stateChanged)
    Q_PROPERTY(QString transportPath READ transportPath NOTIFY stateChanged)
    Q_PROPERTY(bool guestConnected READ guestConnected NOTIFY stateChanged)
    Q_PROPERTY(QString guestName READ guestName NOTIFY stateChanged)
    Q_PROPERTY(QString guestAvatar READ guestAvatar NOTIFY stateChanged)
    Q_PROPERTY(QString mode READ mode NOTIFY stateChanged)
    Q_PROPERTY(QString turn READ turn NOTIFY stateChanged)
    Q_PROPERTY(QString hostChar READ hostChar NOTIFY stateChanged)
    Q_PROPERTY(QString guestChar READ guestChar NOTIFY stateChanged)
    Q_PROPERTY(QVariantMap quality MEMBER m_quality NOTIFY stateChanged)
    Q_PROPERTY(int guestRate MEMBER m_guestRate NOTIFY guestHealthChanged)
    Q_PROPERTY(QString videoMode READ videoMode NOTIFY stateChanged)
    Q_PROPERTY(bool allowGuestKbMouse READ allowGuestKbMouse NOTIFY stateChanged)
    Q_PROPERTY(int rttMs READ rttMs NOTIFY rttChanged)

    // Shared config & feedback
    Q_PROPERTY(QString relayUrl READ relayUrl WRITE setRelayUrl NOTIFY configChanged)
    Q_PROPERTY(QString hostName READ hostName WRITE setHostName NOTIFY configChanged)
    Q_PROPERTY(QString guestNickname READ guestNickname WRITE setGuestNickname NOTIFY configChanged)
    // Own profile picture (id in the shared Duo avatar atlas), used both when hosting and joining.
    Q_PROPERTY(QString myAvatar READ myAvatar WRITE setMyAvatar NOTIFY configChanged)
    Q_PROPERTY(QString lastError READ lastError NOTIFY errorChanged)
    Q_PROPERTY(bool laserMode READ laserMode WRITE setLaserMode NOTIFY laserModeChanged)
    Q_PROPERTY(QString pendingRequestMessage READ pendingRequestMessage NOTIFY pendingRequestChanged)
    Q_PROPERTY(QString bannerMessage READ bannerMessage NOTIFY bannerChanged)
    Q_PROPERTY(QString bannerAccent READ bannerAccent NOTIFY bannerChanged)

    // Native in-app Guest session state
    Q_PROPERTY(bool guestScreenOpen READ guestScreenOpen NOTIFY guestStateChanged)
    Q_PROPERTY(bool guestActive READ guestActive NOTIFY guestStateChanged)
    Q_PROPERTY(bool guestConnecting READ guestConnecting NOTIFY guestStateChanged)
    Q_PROPERTY(bool guestHostConnected READ guestHostConnected NOTIFY guestStateChanged)
    Q_PROPERTY(QString guestRoomCode READ guestRoomCode NOTIFY guestStateChanged)
    Q_PROPERTY(QString guestInitialCode READ guestInitialCode NOTIFY guestStateChanged)
    Q_PROPERTY(QString guestHostName READ guestHostName NOTIFY guestStateChanged)
    Q_PROPERTY(QString guestHostAvatar READ guestHostAvatar NOTIFY guestStateChanged)
    Q_PROPERTY(QString guestGameTitle READ guestGameTitle NOTIFY guestStateChanged)
    Q_PROPERTY(QString guestMode READ guestMode NOTIFY guestStateChanged)
    Q_PROPERTY(QString guestTurn READ guestTurn NOTIFY guestStateChanged)
    Q_PROPERTY(QString guestHostChar READ guestHostChar NOTIFY guestStateChanged)
    Q_PROPERTY(QString guestGuestChar READ guestGuestChar NOTIFY guestStateChanged)
    Q_PROPERTY(bool guestHasVideo READ guestHasVideo NOTIFY guestStateChanged)
    // Last room this guest joined (offered as "Reconectar" for 12 h) and automatic reconnection.
    Q_PROPERTY(QString lastGuestCode READ lastGuestCode NOTIFY guestStateChanged)
    Q_PROPERTY(QString lastGuestHost READ lastGuestHost NOTIFY guestStateChanged)
    Q_PROPERTY(bool lastGuestFresh READ lastGuestFresh NOTIFY guestStateChanged)
    Q_PROPERTY(bool guestReconnecting READ guestReconnecting NOTIFY guestStateChanged)
    Q_PROPERTY(bool guestControllerOnly READ guestControllerOnly NOTIFY guestStateChanged)
    Q_PROPERTY(bool guestAllowKbMouse READ guestAllowKbMouse NOTIFY guestStateChanged)
    Q_PROPERTY(bool guestCanControl READ guestCanControl NOTIFY guestStateChanged)
    Q_PROPERTY(bool guestPendingRequest READ guestPendingRequest NOTIFY guestStateChanged)
    Q_PROPERTY(QString guestTransportPath READ guestTransportPath NOTIFY guestStateChanged)
    Q_PROPERTY(QVariantMap guestHealth MEMBER m_guestHealth NOTIFY guestHealthChanged)
    Q_PROPERTY(int guestRttMs READ guestRttMs NOTIFY guestRttChanged)
    // Dice round ("who plays?") open on this side; role is "host" or "guest".
    Q_PROPERTY(bool diceOpen READ diceOpen NOTIFY diceOpenChanged)
    Q_PROPERTY(QString diceRole READ diceRole NOTIFY diceOpenChanged)
    // Stream handoff ("pasar la transmisión original"): the other side told us it can hold the
    // GeForce NOW stream itself (desktop app signed in), and whether this side owns the Duo
    // session (the person who started it stays its owner after the stream moves).
    Q_PROPERTY(bool peerCanHoldStream READ peerCanHoldStream NOTIFY handoffStateChanged)
    Q_PROPERTY(bool streamOwner READ streamOwner NOTIFY handoffStateChanged)

public:
    explicit ValkyrDuoController(NativeStreamRuntime *runtime = nullptr,
                                 QObject *parent = nullptr);

    void setRuntime(NativeStreamRuntime *runtime);

    [[nodiscard]] bool active() const { return m_active; }
    [[nodiscard]] QString roomCode() const { return m_roomCode; }
    [[nodiscard]] QString inviteUrl() const { return m_inviteUrl; }
    [[nodiscard]] QStringList qrRows() const { return m_qrRows; }
    [[nodiscard]] QString transportMode() const { return m_transportMode; }
    [[nodiscard]] QString transportPath() const { return m_transportPath; }
    [[nodiscard]] bool guestConnected() const { return m_guestConnected; }
    [[nodiscard]] QString guestName() const { return m_guestName; }
    [[nodiscard]] QString guestAvatar() const { return m_guestAvatar; }
    [[nodiscard]] QString myAvatar() const { return m_myAvatar; }
    [[nodiscard]] QString guestHostAvatar() const { return m_guestHostAvatar; }
    [[nodiscard]] QString mode() const { return m_mode; }
    [[nodiscard]] QString turn() const { return m_turn; }
    [[nodiscard]] QString hostChar() const { return m_hostChar; }
    [[nodiscard]] QString guestChar() const { return m_guestChar; }
    [[nodiscard]] QString videoMode() const { return m_videoMode; }
    [[nodiscard]] bool allowGuestKbMouse() const { return m_allowGuestKbMouse; }
    [[nodiscard]] int rttMs() const { return m_rttMs; }
    [[nodiscard]] QString relayUrl() const { return m_relayUrl; }
    [[nodiscard]] QString hostName() const { return m_hostName; }
    [[nodiscard]] QString guestNickname() const { return m_guestNickname; }
    [[nodiscard]] QString lastError() const { return m_lastError; }
    [[nodiscard]] bool laserMode() const { return m_laserMode; }
    [[nodiscard]] QString pendingRequestMessage() const { return m_pendingRequestMessage; }
    [[nodiscard]] QString bannerMessage() const { return m_bannerMessage; }
    [[nodiscard]] QString bannerAccent() const { return m_bannerAccent; }

    [[nodiscard]] bool guestScreenOpen() const { return m_guestScreenOpen; }
    [[nodiscard]] bool guestActive() const { return m_guestActive; }
    [[nodiscard]] bool guestConnecting() const { return m_guestConnecting; }
    [[nodiscard]] bool guestHostConnected() const { return m_guestHostConnected; }
    [[nodiscard]] QString guestRoomCode() const { return m_guestRoomCode; }
    [[nodiscard]] QString guestInitialCode() const { return m_guestInitialCode; }
    [[nodiscard]] QString guestHostName() const { return m_guestHostName; }
    [[nodiscard]] QString guestGameTitle() const { return m_guestGameTitle; }
    [[nodiscard]] QString guestMode() const { return m_guestMode; }
    [[nodiscard]] QString guestTurn() const { return m_guestTurn; }
    [[nodiscard]] QString guestHostChar() const { return m_guestHostChar; }
    [[nodiscard]] QString guestGuestChar() const { return m_guestGuestChar; }
    [[nodiscard]] bool guestHasVideo() const { return m_guestHasVideo; }
    [[nodiscard]] QString lastGuestCode() const { return m_lastGuestCode; }
    [[nodiscard]] QString lastGuestHost() const { return m_lastGuestHost; }
    [[nodiscard]] bool lastGuestFresh() const;
    [[nodiscard]] bool guestReconnecting() const { return m_guestReconnecting; }
    [[nodiscard]] bool guestControllerOnly() const { return m_guestControllerOnly; }
    [[nodiscard]] bool guestAllowKbMouse() const { return m_guestAllowKbMouse; }
    [[nodiscard]] bool guestCanControl() const { return m_guestCanControl; }
    [[nodiscard]] bool guestPendingRequest() const { return m_guestPendingRequest; }
    [[nodiscard]] QString guestTransportPath() const { return m_guestTransportPath; }
    [[nodiscard]] int guestRttMs() const { return m_guestRttMs; }
    [[nodiscard]] bool diceOpen() const { return m_diceOpen; }
    [[nodiscard]] QString diceRole() const { return m_diceRole; }
    [[nodiscard]] bool peerCanHoldStream() const { return m_peerCanHoldStream; }
    [[nodiscard]] bool streamOwner() const { return m_streamOwner; }

    Q_INVOKABLE void setRelayUrl(const QString &url);
    Q_INVOKABLE void setHostName(const QString &name);
    Q_INVOKABLE void setGuestNickname(const QString &name);
    Q_INVOKABLE void setMyAvatar(const QString &id);
    Q_INVOKABLE void setLaserMode(bool enabled);
    Q_INVOKABLE void toggleLaserMode();
    Q_INVOKABLE QString clipboardText() const;

    // Host actions
    Q_INVOKABLE bool startHost(const QString &gameTitle, bool useCloudRelay);
    Q_INVOKABLE bool stopHost();
    Q_INVOKABLE bool setMode(const QString &mode);
    Q_INVOKABLE bool setTurn(const QString &turn);
    Q_INVOKABLE bool toggleTurn();
    Q_INVOKABLE bool reclaimControl();
    Q_INVOKABLE bool setCharacters(const QString &hostChar, const QString &guestChar);
    Q_INVOKABLE bool setAllowGuestKbMouse(bool allow);
    Q_INVOKABLE bool setAdaptive(bool enabled);
    Q_INVOKABLE bool setVideoMode(const QString &videoMode);
    Q_INVOKABLE bool respondControlRequest(bool accepted);
    Q_INVOKABLE bool sendLaserPing(double x, double y);
    Q_INVOKABLE bool openGuestInBrowser(const QString &roomCode,
                                        const QString &customRelayUrl = {});

    // Native in-app Guest actions
    Q_INVOKABLE void openGuestLobby(const QString &initialCodeOrLink = {});
    Q_INVOKABLE void closeGuestLobby();
    Q_INVOKABLE bool rejoinLastGuest();
    Q_INVOKABLE void cancelGuestReconnect();
    Q_INVOKABLE bool joinGuest(const QString &codeOrInvite, bool controllerOnly = false);
    Q_INVOKABLE bool leaveGuest();
    Q_INVOKABLE bool guestRequestControl();
    Q_INVOKABLE bool guestPanicHandoff();
    Q_INVOKABLE bool guestSendLaserPing(double x, double y);

    // Dice (opennow-duo dice.rs): the host opens a round, the guest asks for one.
    Q_INVOKABLE bool openDice();
    // Commands from the dice table: {op: "throw"|"close"|"open"|"request", round, value, launch}.
    Q_INVOKABLE bool diceCommand(const QVariantMap &command);
    Q_INVOKABLE void hideDiceLocally();

    // Stream handoff. sendStreamHandoff goes to the peer through whichever side is active
    // (host or guest); the other two start a Duo session for the swapped roles without
    // touching the owner flag.
    Q_INVOKABLE bool sendStreamHandoff(const QVariantMap &message);
    Q_INVOKABLE bool startHostForHandoff(const QVariantMap &offer);
    Q_INVOKABLE bool joinGuestForHandoff(const QString &roomCode);
    Q_INVOKABLE QString newRoomCode() const;
    Q_INVOKABLE void showHandoffBanner(const QString &message, const QString &accent);
    /// One JSON line in diagnostics/duo-sessions/duo-handoff.jsonl (and the app log): every
    /// step of a stream handoff on this side, keyed by the handoff id both sides share.
    Q_INVOKABLE void logHandoff(const QString &event, const QVariantMap &fields = {});
    Q_INVOKABLE QString newHandoffId() const;

signals:
    void stateChanged();
    void rttChanged();
    void guestStateChanged();
    void guestHealthChanged();
    void guestRttChanged();
    void configChanged();
    void errorChanged();
    void laserModeChanged();
    void pendingRequestChanged();
    void bannerChanged();
    void diceOpenChanged();
    void diceEvent(const QVariantMap &event);
    void laserPingReceived(double x, double y, const QString &color,
                           const QString &label, const QString &sender);
    /// The host's game cursor (raw GFN cursor message) for the guest's video surface.
    void guestCursorReceived(const QByteArray &bytes);
    void handoffStateChanged();
    /// A `stream_handoff` message from the peer; role is "host" (we are hosting) or "guest".
    void streamHandoffReceived(const QVariantMap &message, const QString &role);

private slots:
    void handleStreamerEvent(const QJsonObject &event);
    void handleStreamerResponse(const QJsonObject &response);

private:
    bool sendDuoCommand(const QJsonObject &payload);
    bool sendGuestCommand(const QJsonObject &payload);
    void handleGuestEvent(const QJsonObject &event);
    void handleDiceEvent(const QJsonObject &event, const QString &role);
    void setDiceOpen(bool open, const QString &role);
    void showBanner(const QString &message, const QString &accent);
    void setError(const QString &error);
    void loadConfig();
    // Relay precedence: typed by hand > client-config.json (remote) > last relay that worked.
    void recomputeRelay();
    void rememberResolvedRelay(const QString &url);
    void fetchRemoteConfig();
    void saveConfig() const;

    QPointer<NativeStreamRuntime> m_runtime;
    bool m_active = false;
    QString m_roomCode;
    QString m_inviteUrl;
    QStringList m_qrRows;
    QString m_transportMode = QStringLiteral("lan");
    QString m_transportPath = QStringLiteral("lan");
    bool m_guestConnected = false;
    QString m_guestName;
    QString m_guestAvatar;
    QString m_myAvatar;
    QString m_guestHostAvatar;
    QString m_mode = QStringLiteral("relay");
    QString m_turn = QStringLiteral("host");
    QString m_hostChar;
    QString m_guestChar;
    QString m_videoMode = QStringLiteral("webrtc");
    bool m_allowGuestKbMouse = true;
    int m_rttMs = -1;
    QString m_relayUrl;
    QString m_hostName = QStringLiteral("Anfitrión");
    QString m_guestNickname = QStringLiteral("Invitado");
    QString m_lastError;
    bool m_laserMode = false;
    QString m_pendingRequestMessage;
    QString m_bannerMessage;
    QString m_bannerAccent = QStringLiteral("#10B981");
    QTimer m_bannerTimer;
    QTimer m_requestTimer;
    QTimer m_guestReconnectTimer;
    QString m_manualRelay;
    QString m_remoteRelay;
    QString m_lastRelay;
    QNetworkAccessManager *m_configNet = nullptr;
    QString m_lastGuestCode;
    QString m_lastGuestHost;
    qint64 m_lastGuestAtMs = 0;
    bool m_guestUserLeft = false;
    bool m_guestWasActive = false;
    bool m_guestReconnecting = false;
    int m_guestReconnectAttempts = 0;
    void rememberGuestRoom();
    void startGuestReconnect();
    void stopGuestReconnect();

    // Native in-app Guest state
    bool m_guestScreenOpen = false;
    bool m_guestActive = false;
    bool m_guestConnecting = false;
    bool m_guestHostConnected = false;
    QString m_guestRoomCode;
    QString m_guestInitialCode;
    QString m_guestHostName = QStringLiteral("Anfitrión");
    QString m_guestGameTitle;
    QString m_guestMode = QStringLiteral("relay");
    QString m_guestTurn = QStringLiteral("host");
    QString m_guestHostChar;
    QString m_guestGuestChar;
    bool m_guestHasVideo = false;
    bool m_guestControllerOnly = false;
    bool m_guestAllowKbMouse = false;
    bool m_guestCanControl = false;
    bool m_guestPendingRequest = false;
    QString m_guestTransportPath = QStringLiteral("wss");
    QVariantMap m_guestHealth;
    QVariantMap m_quality;
    int m_guestRate = 0;
    int m_guestRttMs = -1;
    bool m_diceOpen = false;
    QString m_diceRole;
    bool m_peerCanHoldStream = false;
    bool m_streamOwner = true;
    bool m_handoffSwap = false;
    // Room created by a handoff in which this side stays the owner: rejoining it (reconnect,
    // "Reconectar") keeps the owner flag and the owner's name.
    QString m_ownerRoom;
    bool m_sentGuestCaps = false;
    QByteArray m_lastGameCursor;
    bool m_sentHostCaps = false;
    void setPeerCanHoldStream(bool value);
    void sendHandoffCaps(const QString &role);
};
