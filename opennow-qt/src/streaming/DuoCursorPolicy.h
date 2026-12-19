#pragma once
namespace DuoCursorPolicy {
constexpr bool hide(bool relative, bool composited, bool manualAbsolute, bool guest)
{
    return relative || (composited && !manualAbsolute && !guest);
}
}
