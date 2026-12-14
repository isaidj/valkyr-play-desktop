#pragma once

class QWindow;
struct QRhiSwapChainProxyData;

struct MetalPresentationConfig
{
    bool displaySyncEnabled = true;
    bool opaqueLayer = false;
    int maximumDrawableCount = 3;
};

bool resetMetalSdrOutput(QWindow *window, const QRhiSwapChainProxyData &proxy);
bool configureMetalPresentation(QWindow *window, const QRhiSwapChainProxyData &proxy,
                                const MetalPresentationConfig &config);

