#include "streaming/rendering/MetalHdrOutput.h"

#include <QThread>
#include <QWindow>
#include <rhi/qrhi.h>

#import <AppKit/NSView.h>
#import <QuartzCore/CAMetalLayer.h>

namespace {
CAMetalLayer *resolveMetalLayer(QWindow *window, const QRhiSwapChainProxyData &proxy)
{
    auto *layer = static_cast<CAMetalLayer *>(proxy.reserved[0]);
    if (!layer && window && QThread::currentThread() == window->thread()) {
        auto *view = reinterpret_cast<NSView *>(window->winId());
        layer = static_cast<CAMetalLayer *>(view.layer);
    }
    if (![layer isKindOfClass:[CAMetalLayer class]]) return nullptr;
    return layer;
}
}

bool resetMetalSdrOutput(QWindow *window, const QRhiSwapChainProxyData &proxy)
{
    auto *layer = resolveMetalLayer(window, proxy);
    if (!layer) return false;
    const auto colorSpace = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!colorSpace) return false;
    layer.colorspace = colorSpace;
    layer.wantsExtendedDynamicRangeContent = NO;
    CGColorSpaceRelease(colorSpace);
    return true;
}

bool configureMetalPresentation(QWindow *window, const QRhiSwapChainProxyData &proxy,
                                const MetalPresentationConfig &config)
{
    auto *layer = resolveMetalLayer(window, proxy);
    if (!layer) return false;
    const NSUInteger drawables = config.maximumDrawableCount >= 3 ? 3u : 2u;
    if (layer.maximumDrawableCount != drawables)
        layer.maximumDrawableCount = drawables;
    if (layer.presentsWithTransaction)
        layer.presentsWithTransaction = NO;
    if (!layer.allowsNextDrawableTimeout)
        layer.allowsNextDrawableTimeout = YES;
    const BOOL wantSync = config.displaySyncEnabled ? YES : NO;
    if (layer.displaySyncEnabled != wantSync)
        layer.displaySyncEnabled = wantSync;
    const BOOL wantOpaque = config.opaqueLayer ? YES : NO;
    if (layer.opaque != wantOpaque)
        layer.opaque = wantOpaque;
    return true;
}
