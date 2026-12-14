#pragma once

#include <QObject>
#include <QString>
#include <memory>

class NativeStreamRuntime;
class QQuickWindow;

class StreamPresentation final : public QObject
{
    Q_OBJECT
    Q_PROPERTY(QString vsyncMode READ vsyncMode WRITE setVsyncMode NOTIFY vsyncModeChanged)
    Q_PROPERTY(int targetFps READ targetFps WRITE setTargetFps NOTIFY targetFpsChanged)

public:
    explicit StreamPresentation(NativeStreamRuntime *runtime, QObject *parent = nullptr);
    ~StreamPresentation() override;
    void attach(QQuickWindow *window);

    [[nodiscard]] QString vsyncMode() const;
    void setVsyncMode(const QString &mode);
    [[nodiscard]] int targetFps() const;
    void setTargetFps(int fps);

signals:
    void vsyncModeChanged();
    void targetFpsChanged();

protected:
    bool eventFilter(QObject *object, QEvent *event) override;

private:
    void snapshotWindow();
    void updateOutput();
    void onFrameSwapped();
    struct State;
    std::unique_ptr<State> d;
};
