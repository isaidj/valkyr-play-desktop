#pragma once

#include <algorithm>
#include <cstdint>
#include <string_view>

enum class StreamPresentationMode { Baseline, FixedRefresh, Vrr };
enum class StreamVsyncMode { Adaptive, On, Off };

constexpr StreamVsyncMode parseStreamVsyncMode(std::string_view value)
{
    if (value == "on") return StreamVsyncMode::On;
    if (value == "off") return StreamVsyncMode::Off;
    return StreamVsyncMode::Adaptive;
}

constexpr std::uint64_t computeTargetFramePeriodNs(int requestedFps, double displayRefreshHz)
{
    double hz = 0.0;
    if (requestedFps >= 30 && requestedFps <= 360) {
        hz = static_cast<double>(requestedFps);
    } else if (displayRefreshHz >= 30.0 && displayRefreshHz <= 360.0) {
        hz = displayRefreshHz;
    } else {
        hz = 60.0;
    }
    return static_cast<std::uint64_t>(1'000'000'000.0 / hz);
}

struct AdaptiveVsyncConfig
{
    std::uint64_t slipTriggerPercent = 128;
    std::uint64_t severeSlipPercent = 175;
    std::uint64_t cleanCeilingPercent = 115;
    std::uint64_t maxTrackedIntervalNs = 150'000'000ull;
    std::uint64_t restoreHoldNs = 1'500'000'000ull;
    int lateStreakThreshold = 2;
};

class AdaptiveVsyncController
{
public:
    explicit constexpr AdaptiveVsyncController(AdaptiveVsyncConfig config = {})
        : m_config(config)
    {
    }

    constexpr void reset()
    {
        m_lastSwapNs = 0;
        m_lastDropNs = 0;
        m_cleanSinceNs = 0;
        m_lateStreak = 0;
        m_noVsync = false;
    }

    constexpr bool adaptiveNoVsync() const { return m_noVsync; }

    constexpr bool observeSwap(std::uint64_t nowNs, std::uint64_t targetPeriodNs)
    {
        if (targetPeriodNs == 0) return m_noVsync;
        if (m_lastSwapNs == 0 || nowNs <= m_lastSwapNs) {
            m_lastSwapNs = nowNs;
            return m_noVsync;
        }
        const std::uint64_t deltaNs = nowNs - m_lastSwapNs;
        m_lastSwapNs = nowNs;
        if (deltaNs > m_config.maxTrackedIntervalNs) {
            m_lateStreak = 0;
            m_cleanSinceNs = 0;
            return m_noVsync;
        }
        const std::uint64_t severeThreshold = (targetPeriodNs * m_config.severeSlipPercent) / 100ull;
        const std::uint64_t slipThreshold = (targetPeriodNs * m_config.slipTriggerPercent) / 100ull;
        const std::uint64_t cleanCeiling = (targetPeriodNs * m_config.cleanCeilingPercent) / 100ull;

        if (deltaNs > severeThreshold) {
            m_noVsync = true;
            m_lastDropNs = nowNs;
            m_cleanSinceNs = 0;
            m_lateStreak = 0;
            return m_noVsync;
        }
        if (deltaNs > slipThreshold) {
            ++m_lateStreak;
            m_cleanSinceNs = 0;
            if (m_lateStreak >= m_config.lateStreakThreshold) {
                m_noVsync = true;
                m_lastDropNs = nowNs;
                m_lateStreak = 0;
            }
            return m_noVsync;
        }
        if (deltaNs <= cleanCeiling) {
            m_lateStreak = 0;
            if (m_noVsync) {
                if (m_cleanSinceNs == 0) {
                    m_cleanSinceNs = nowNs;
                } else if (nowNs >= m_lastDropNs
                        && (nowNs - m_lastDropNs) >= m_config.restoreHoldNs
                        && (nowNs - m_cleanSinceNs) >= m_config.restoreHoldNs) {
                    m_noVsync = false;
                    m_cleanSinceNs = 0;
                }
            }
        } else if (m_noVsync) {
            m_cleanSinceNs = 0;
        }
        return m_noVsync;
    }

    constexpr bool resolveNoVsync(StreamVsyncMode mode, bool streaming,
                                  bool vrrActive, bool baselineNoVsync) const
    {
        if (!streaming) return baselineNoVsync;
        if (vrrActive) return true;
        switch (mode) {
        case StreamVsyncMode::On:
            return false;
        case StreamVsyncMode::Off:
            return true;
        case StreamVsyncMode::Adaptive:
            return m_noVsync;
        }
        return false;
    }

private:
    AdaptiveVsyncConfig m_config;
    std::uint64_t m_lastSwapNs = 0;
    std::uint64_t m_lastDropNs = 0;
    std::uint64_t m_cleanSinceNs = 0;
    int m_lateStreak = 0;
    bool m_noVsync = false;
};

struct StreamPresentationInputs
{
    bool streaming = false;
    bool cloudGsync = false;
    bool active = false;
    bool exposed = false;
    bool fullscreen = false;
    bool tearingSupported = false;
    bool vrrPossible = false;
    bool vrrRequested = false;
};

constexpr StreamPresentationMode streamPresentationMode(const StreamPresentationInputs &input)
{
    if (!input.streaming) return StreamPresentationMode::Baseline;
    return input.cloudGsync && input.active && input.exposed && input.fullscreen
            && input.tearingSupported && input.vrrPossible && input.vrrRequested
        ? StreamPresentationMode::Vrr : StreamPresentationMode::FixedRefresh;
}

constexpr bool streamPresentationNoVsync(StreamPresentationMode mode, bool baselineNoVsync)
{
    return mode == StreamPresentationMode::Vrr
        || (mode == StreamPresentationMode::Baseline && baselineNoVsync);
}

struct StreamPresentationVrrPolicy
{
    bool possible;
    bool requested;
};

constexpr StreamPresentationVrrPolicy streamPresentationVrrPolicy(std::uint32_t flags)
{
    constexpr std::uint32_t enabled = 1u;
    constexpr std::uint32_t possible = 2u;
    constexpr std::uint32_t requested = 4u;
    return {bool(flags & (possible | enabled)), bool(flags & (requested | enabled))};
}

struct StreamPresentationRecreation
{
    bool created;
    bool applied;
};

template<typename SwapChain, typename Flags, typename Accept = bool (*)()>
StreamPresentationRecreation recreateStreamPresentationSwapChain(SwapChain &swapChain, Flags flags,
    Accept accept = +[] { return true; })
{
    const auto proxy = swapChain.proxyData();
    const auto previous = swapChain.flags();
    swapChain.destroy();
    swapChain.setProxyData(proxy);
    swapChain.setFlags(flags);
    if (swapChain.createOrResize() && accept()) return {true, true};
    swapChain.destroy();
    swapChain.setProxyData(proxy);
    swapChain.setFlags(previous);
    return {swapChain.createOrResize() && accept(), false};
}
