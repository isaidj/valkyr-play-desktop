#include "../src/streaming/DuoCursorPolicy.h"
using namespace DuoCursorPolicy;
// Relative capture always hides the local cursor. A guest gets local feedback
// even when the native runtime defaults to a composited server cursor.
static_assert(!hide(false, true, false, true));
static_assert(hide(true, true, false, true));
static_assert(hide(false, true, false, false));
static_assert(!hide(false, true, true, false));
static_assert(!hide(false, false, false, false));
