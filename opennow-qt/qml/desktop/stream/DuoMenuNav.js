.pragma library

// Keyboard / controller navigation for the Valkyr Duo menus. `items` is the menu's focus order;
// rows that sit side by side share a `navRow` name (left/right move inside it, up/down leave it).

function usable(item) {
    return Boolean(item && item.visible && item.enabled)
}

function rowOf(item) {
    return item && item.navRow !== undefined ? String(item.navRow) : ""
}

// Returns the item that should take focus for "up", "down", "left" or "right", or null to keep it.
function next(items, direction) {
    const list = items.filter(usable)
    if (list.length === 0)
        return null
    const index = list.findIndex(item => item.activeFocus)
    if (index < 0)
        return list[0]
    const row = rowOf(list[index])
    if (direction === "left" || direction === "right") {
        const j = index + (direction === "right" ? 1 : -1)
        return row !== "" && j >= 0 && j < list.length && rowOf(list[j]) === row ? list[j] : null
    }
    const step = direction === "down" ? 1 : -1
    let j = index + step
    while (row !== "" && j >= 0 && j < list.length && rowOf(list[j]) === row)
        j += step
    if (j < 0 || j >= list.length)
        return null
    // Entering a side-by-side row from below lands on its first item, like from above.
    const target = rowOf(list[j])
    while (step < 0 && target !== "" && j > 0 && rowOf(list[j - 1]) === target)
        j -= 1
    return list[j]
}

function first(items) {
    const list = items.filter(usable)
    return list.length > 0 ? list[0] : null
}
