#pragma once

#include <QJsonObject>
#include <QObject>
#include <QPointer>
#include <QString>
#include <QTimer>

class NativeStreamRuntime;

class ValkyrDuoController final : public QObject
{
    Q_OBJECT
    Q_PROPERTY(bool active READ active NOTIFY stateChanged)
    Q_PROPERTY(QString roomCode READ roomCode NOTIFY stateChanged)
    Q_PROPERTY(QString inviteUrl READ inviteUrl NOTIFY stateChanged)
    Q_PROPERTY(QString transportMode READ transportMode NOTIFY stateChanged)
    Q_PROPERTY(QString transportPath READ transportPath NOTIFY stateChanged)
    Q_PROPERTY(bool guestConnected READ guestConnected NOTIFY stateChanged)
    Q_PROPERTY(QString guestName READ guestName NOTIFY stateChanged)
    Q_PROPERTY(QString mode READ mode NOTIFY stateChanged)
    Q_PROPERTY(QString turn READ turn NOTIFY stateChanged)
    Q_PROPERTY(QString hostChar READ hostChar NOTIFY stateChanged)
    Q_PROPERTY(QString guestChar READ guestChar NOTIFY stateChanged)
    Q_PROPERTY(QString videoMode READ videoMode NOTIFY stateChanged)
    Q_PROPERTY(bool allowGuestKbMouse READ allowGuestKbMouse NOTIFY stateChanged)
    Q_PROPERTY(int rttMs READ rttMs NOTIFY rttChanged)
    Q_PROPERTY(QString relayUrl READ relayUrl WRITE setRelayUrl NOTIFY configChanged)
    Q_PROPERTY(QString hostName READ hostName WRITE setHostName NOTIFY configChanged)
    Q_PROPERTY(QString lastError READ lastError NOTIFY errorChanged)
    Q_PROPERTY(bool laserMode READ laserMode WRITE setLaserMode NOTIFY laserModeChanged)
    Q_PROPERTY(QString pendingRequestMessage READ pendingRequestMessage NOTIFY pendingRequestChanged)
    Q_PROPERTY(QString bannerMessage READ bannerMessage NOTIFY bannerChanged)
    Q_PROPERTY(QString bannerAccent READ bannerAccent NOTIFY bannerChanged)

public:
    explicit ValkyrDuoController(NativeStreamRuntime *runtime = nullptr,
                                 QObject *parent = nullptr);

    void setRuntime(NativeStreamRuntime *runtime);

    [[nodiscard]] bool active() const { return m_active; }
    [[nodiscard]] QString roomCode() const { return m_roomCode; }
    [[nodiscard]] QString inviteUrl() const { return m_inviteUrl; }
    [[nodiscard]] QString transportMode() const { return m_transportMode; }
    [[nodiscard]] QString transportPath() const { return m_transportPath; }
    [[nodiscard]] bool guestConnected() const { return m_guestConnected; }
    [[nodiscard]] QString guestName() const { return m_guestName; }
    [[nodiscard]] QString mode() const { return m_mode; }
    [[nodiscard]] QString turn() const { return m_turn; }
    [[nodiscard]] QString hostChar() const { return m_hostChar; }
    [[nodiscard]] QString guestChar() const { return m_guestChar; }
    [[nodiscard]] QString videoMode() const { return m_videoMode; }
    [[nodiscard]] bool allowGuestKbMouse() const { return m_allowGuestKbMouse; }
    [[nodiscard]] int rttMs() const { return m_rttMs; }
    [[nodiscard]] QString relayUrl() const { return m_relayUrl; }
    [[nodiscard]] QString hostName() const { return m_hostName; }
    [[nodiscard]] QString lastError() const { return m_lastError; }
    [[nodiscard]] bool laserMode() const { return m_laserMode; }
    [[nodiscard]] QString pendingRequestMessage() const { return m_pendingRequestMessage; }
    [[nodiscard]] QString bannerMessage() const { return m_bannerMessage; }
    [[nodiscard]] QString bannerAccent() const { return m_bannerAccent; }

    Q_INVOKABLE void setRelayUrl(const QString &url);
    Q_INVOKABLE void setHostName(const QString &name);
    Q_INVOKABLE void setLaserMode(bool enabled);
    Q_INVOKABLE void toggleLaserMode();

    Q_INVOKABLE bool startHost(const QString &gameTitle, bool useCloudRelay);
    Q_INVOKABLE bool stopHost();
    Q_INVOKABLE bool setMode(const QString &mode);
    Q_INVOKABLE bool setTurn(const QString &turn);
    Q_INVOKABLE bool toggleTurn();
    Q_INVOKABLE bool reclaimControl();
    Q_INVOKABLE bool setCharacters(const QString &hostChar, const QString &guestChar);
    Q_INVOKABLE bool setAllowGuestKbMouse(bool allow);
    Q_INVOKABLE bool setVideoMode(const QString &videoMode);
    Q_INVOKABLE bool respondControlRequest(bool accepted);
    Q_INVOKABLE bool sendLaserPing(double x, double y);
    Q_INVOKABLE bool openGuestInBrowser(const QString &roomCode,
                                        const QString &customRelayUrl = {});

signals:
    void stateChanged();
    void rttChanged();
    void configChanged();
    void errorChanged();
    void laserModeChanged();
    void pendingRequestChanged();
    void bannerChanged();
    void laserPingReceived(double x, double y, const QString &color,
                           const QString &label, const QString &sender);

private slots:
    void handleStreamerEvent(const QJsonObject &event);
    void handleStreamerResponse(const QJsonObject &response);

private:
    bool sendDuoCommand(const QJsonObject &payload);
    void showBanner(const QString &message, const QString &accent);
    void setError(const QString &error);
    void loadConfig();
    void saveConfig() const;

    QPointer<NativeStreamRuntime> m_runtime;
    bool m_active = false;
    QString m_roomCode;
    QString m_inviteUrl;
    QString m_transportMode = QStringLiteral("lan");
    QString m_transportPath = QStringLiteral("lan");
    bool m_guestConnected = false;
    QString m_guestName;
    QString m_mode = QStringLiteral("relay");
    QString m_turn = QStringLiteral("host");
    QString m_hostChar;
    QString m_guestChar;
    QString m_videoMode = QStringLiteral("webrtc");
    bool m_allowGuestKbMouse = false;
    int m_rttMs = -1;
    QString m_relayUrl;
    QString m_hostName = QStringLiteral("Anfitrión");
    QString m_lastError;
    bool m_laserMode = false;
    QString m_pendingRequestMessage;
    QString m_bannerMessage;
    QString m_bannerAccent = QStringLiteral("#10B981");
    QTimer m_bannerTimer;
    QTimer m_requestTimer;
};
