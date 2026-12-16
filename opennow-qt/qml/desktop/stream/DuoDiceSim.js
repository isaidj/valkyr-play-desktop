.pragma library
// Valkyr Duo dice for the Qt desktop app: a small fixed-step rigid-body simulation of two dice in a tray,
// plus the projection used to draw them on a Canvas. Same rules as the phone's 3D dice page
// (prototypes/duo-dice): the value of a throw is chosen when it is launched and the die is relabelled
// with one of the 24 rotations of a real die so the face that lands up carries that value.

var STEP = 1 / 120;
var GRAVITY = -32;
var HALF = 0.5;
var INV_INERTIA = 6; // cube of side 1, mass 1
var FACE_VALUES = [3, 4, 1, 6, 2, 5]; // +x, -x, +y, -y, +z, -z
var NORMALS = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]];
var PIPS = {
    1: [[0.5, 0.5]],
    2: [[0.27, 0.27], [0.73, 0.73]],
    3: [[0.27, 0.27], [0.5, 0.5], [0.73, 0.73]],
    4: [[0.27, 0.27], [0.73, 0.27], [0.27, 0.73], [0.73, 0.73]],
    5: [[0.27, 0.27], [0.73, 0.27], [0.5, 0.5], [0.27, 0.73], [0.73, 0.73]],
    6: [[0.27, 0.25], [0.73, 0.25], [0.27, 0.5], [0.73, 0.5], [0.27, 0.75], [0.73, 0.75]]
};

// ---------- small vector / quaternion helpers ----------
function add(a, b) { return [a[0] + b[0], a[1] + b[1], a[2] + b[2]]; }
function sub(a, b) { return [a[0] - b[0], a[1] - b[1], a[2] - b[2]]; }
function scale(a, s) { return [a[0] * s, a[1] * s, a[2] * s]; }
function dot(a, b) { return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]; }
function cross(a, b) { return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]; }
function len(a) { return Math.sqrt(dot(a, a)); }
function norm(a) { var l = len(a) || 1; return scale(a, 1 / l); }

function qmul(a, b) {
    return [a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
            a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
            a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
            a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2]];
}
function qnorm(q) { var l = Math.sqrt(q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]) || 1; return [q[0] / l, q[1] / l, q[2] / l, q[3] / l]; }
function qrot(q, v) {
    var u = [q[0], q[1], q[2]], s = q[3];
    var t = scale(cross(u, v), 2);
    return add(add(v, scale(t, s)), cross(u, t));
}
function qFromAxisAngle(axis, angle) { var s = Math.sin(angle / 2); var n = norm(axis); return [n[0] * s, n[1] * s, n[2] * s, Math.cos(angle / 2)]; }

// ---------- random (seeded so a throw can be simulated twice identically) ----------
function rng(seed) {
    var s = (seed >>> 0) || 1;
    return function () { s ^= s << 13; s >>>= 0; s ^= s >>> 17; s ^= s << 5; s >>>= 0; return s / 4294967296; };
}

// ---------- world ----------
function makeTray(halfW, halfD) { return { minX: -halfW, maxX: halfW, minZ: -halfD, maxZ: halfD, ceiling: 7 }; }
function planesOf(tray) {
    return [
        { n: [0, 1, 0], d: 0, e: 0.32, mu: 0.28 },
        { n: [-1, 0, 0], d: -tray.maxX, e: 0.55, mu: 0.05 },
        { n: [1, 0, 0], d: tray.minX, e: 0.55, mu: 0.05 },
        { n: [0, 0, -1], d: -tray.maxZ, e: 0.55, mu: 0.05 },
        { n: [0, 0, 1], d: tray.minZ, e: 0.55, mu: 0.05 },
        { n: [0, -1, 0], d: -tray.ceiling, e: 0.3, mu: 0.05 }
    ];
}

function makeDie(who, side) {
    return { who: who, side: side, p: [side * 3, HALF, 0], v: [0, 0, 0], q: [0, 0, 0, 1], w: [0, 0, 0],
             status: "ready", sleepFor: 0, age: 0, labels: FACE_VALUES.slice(), target: 0, value: 0, kinematic: false };
}
function cloneBody(d) {
    return { who: d.who, side: d.side, p: d.p.slice(), v: d.v.slice(), q: d.q.slice(), w: d.w.slice(),
             status: d.status, sleepFor: d.sleepFor, age: d.age, labels: d.labels, target: d.target, value: d.value, kinematic: false };
}

var CORNERS = (function () {
    var out = [];
    for (var i = 0; i < 8; i++) out.push([(i & 1) ? HALF : -HALF, (i & 2) ? HALF : -HALF, (i & 4) ? HALF : -HALF]);
    return out;
})();

function stepBody(d, planes) {
    if (d.kinematic || d.status === "sleeping") return;
    d.age += STEP;
    d.v[1] += GRAVITY * STEP;
    d.p = add(d.p, scale(d.v, STEP));
    var wl = len(d.w);
    if (wl > 1e-6) d.q = qnorm(qmul(qFromAxisAngle(d.w, wl * STEP), d.q));
    var touching = false;
    for (var iter = 0; iter < 3; iter++) {
        for (var pi = 0; pi < planes.length; pi++) {
            var pl = planes[pi];
            var deepest = 0;
            for (var ci = 0; ci < 8; ci++) {
                var r = qrot(d.q, CORNERS[ci]);
                var c = add(d.p, r);
                var depth = pl.d - dot(pl.n, c);
                if (depth <= 0) continue;
                if (pi === 0) touching = true;
                deepest = Math.max(deepest, depth);
                var vp = add(d.v, cross(d.w, r));
                var vn = dot(vp, pl.n);
                if (vn >= 0) continue;
                var rn = cross(r, pl.n);
                var e = vn < -1.2 ? pl.e : 0;
                var j = -(1 + e) * vn / (1 + INV_INERTIA * dot(rn, rn));
                d.v = add(d.v, scale(pl.n, j));
                d.w = add(d.w, scale(rn, INV_INERTIA * j));
                // friction
                vp = add(d.v, cross(d.w, r));
                var vt = sub(vp, scale(pl.n, dot(vp, pl.n)));
                var vtl = len(vt);
                if (vtl > 1e-5) {
                    var t = scale(vt, 1 / vtl);
                    var rt = cross(r, t);
                    var jt = Math.min(pl.mu * j, vtl / (1 + INV_INERTIA * dot(rt, rt)));
                    d.v = sub(d.v, scale(t, jt));
                    d.w = sub(d.w, scale(rt, INV_INERTIA * jt));
                }
            }
            if (deepest > 0) d.p = add(d.p, scale(pl.n, deepest * 0.6));
        }
    }
    var lin = touching ? 0.6 : 0.1, ang = touching ? 1.4 : 0.12;
    d.v = scale(d.v, Math.max(0, 1 - lin * STEP));
    d.w = scale(d.w, Math.max(0, 1 - ang * STEP));
    if (len(d.v) < 0.15 && len(d.w) < 0.25 && touching) {
        d.sleepFor += STEP;
        if (d.sleepFor > 0.35) { d.status = "sleeping"; d.v = [0, 0, 0]; d.w = [0, 0, 0]; }
    } else d.sleepFor = 0;
}

function collideDice(a, b) {
    var dpos = sub(b.p, a.p), dist = len(dpos), min = 1.15;
    if (dist >= min || dist < 1e-6) return false;
    var n = scale(dpos, 1 / dist), push = (min - dist) / 2;
    if (!a.kinematic) a.p = sub(a.p, scale(n, push));
    if (!b.kinematic) b.p = add(b.p, scale(n, push));
    var rel = dot(sub(b.v, a.v), n);
    if (rel < 0) {
        var j = -(1.45) * rel / 2;
        if (!a.kinematic) { a.v = sub(a.v, scale(n, j)); if (a.status === "sleeping") { a.status = "rolling"; a.sleepFor = 0; } }
        if (!b.kinematic) { b.v = add(b.v, scale(n, j)); if (b.status === "sleeping") { b.status = "rolling"; b.sleepFor = 0; } }
    }
    return true;
}

function topIndex(q) {
    var best = -2, index = 0;
    for (var i = 0; i < 6; i++) { var w = qrot(q, NORMALS[i]); if (w[1] > best) { best = w[1]; index = i; } }
    return { index: index, flat: best > 0.93 };
}

// ---------- forced results ----------
var ROTATIONS = (function () {
    var out = [], perms = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
    for (var a = 0; a < perms.length; a++) for (var sg = 0; sg < 8; sg++) {
        var m = [[0, 0, 0], [0, 0, 0], [0, 0, 0]];
        for (var r = 0; r < 3; r++) m[r][perms[a][r]] = (sg >> r) & 1 ? -1 : 1;
        var det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
        if (det === 1) out.push(m);
    }
    return out;
})();
function labelsFor(faceIndex, value, random) {
    var options = [];
    for (var k = 0; k < ROTATIONS.length; k++) {
        var m = ROTATIONS[k], labels = [];
        for (var i = 0; i < 6; i++) {
            var n = NORMALS[i];
            var r = [m[0][0] * n[0] + m[1][0] * n[1] + m[2][0] * n[2], m[0][1] * n[0] + m[1][1] * n[1] + m[2][1] * n[2], m[0][2] * n[0] + m[1][2] * n[1] + m[2][2] * n[2]];
            for (var j = 0; j < 6; j++) if (NORMALS[j][0] === r[0] && NORMALS[j][1] === r[1] && NORMALS[j][2] === r[2]) { labels.push(FACE_VALUES[j]); break; }
        }
        if (labels[faceIndex] === value) options.push(labels);
    }
    return options.length ? options[Math.floor((random || Math.random)() * options.length)] : FACE_VALUES.slice();
}

// ---------- throws ----------
function handPos(d, tray, t, power) {
    var jit = 0.06 + power * 0.14, cz = (tray.minZ + tray.maxZ) / 2;
    var bx = d.side < 0 ? tray.minX + 1.4 : tray.maxX - 1.4;
    return [bx + Math.sin(t * 41) * jit, 2.2 + Math.sin(t * 33) * jit + power * 0.4, cz + 0.8 + Math.cos(t * 37) * jit];
}
function launch(d, tray, power, seed) {
    var r = rng(seed);
    var rand = function (a, b) { return a + r() * (b - a); };
    var width = tray.maxX - tray.minX;
    var speed = (2.5 + power * 4.5) * Math.max(0.55, Math.min(1.2, width / 11));
    d.kinematic = false;
    d.v = [-d.side * speed, rand(1, 3) + power * 3, rand(-2, 2)];
    var spin = 10 + power * 22;
    d.w = [rand(-spin, spin), rand(-spin, spin), rand(-spin, spin)];
    d.status = "rolling"; d.sleepFor = 0; d.age = 0; d.value = 0;
}
/** Which face lands up if this die rolls alone from its current state. */
function predictTop(d, tray) {
    var b = cloneBody(d), planes = planesOf(tray);
    for (var i = 0; i < 120 * 8 && b.status !== "sleeping"; i++) stepBody(b, planes);
    return topIndex(b.q).index;
}
function placeAtSide(d, tray) {
    d.p = [d.side < 0 ? tray.minX + 1 : tray.maxX - 1, HALF, 0];
    d.v = [0, 0, 0]; d.w = [0, 0, 0];
}

// ---------- projection for drawing ----------
// Fixed camera above and in front of the tray, looking at its centre.
function camera(widthPx, heightPx) {
    var aspect = widthPx / Math.max(1, heightPx);
    var eye = [0, 10.5, 9.2], target = [0, 0, 0.2];
    var f = norm(sub(target, eye)), r = norm(cross(f, [0, 1, 0])), u = cross(r, f);
    var fov = 36 * Math.PI / 180, k = 1 / Math.tan(fov / 2);
    return { eye: eye, f: f, r: r, u: u, k: k, aspect: aspect, w: widthPx, h: heightPx };
}
function project(cam, p) {
    var d = sub(p, cam.eye), z = dot(d, cam.f);
    var x = dot(d, cam.r) * cam.k / (z * cam.aspect), y = dot(d, cam.u) * cam.k / z;
    return [(x * 0.5 + 0.5) * cam.w, (-y * 0.5 + 0.5) * cam.h, z];
}
/** Point on the floor (y = 0) under a screen position in normalised device coordinates. */
function groundAt(cam, nx, ny) {
    var dir = norm(add(cam.f, add(scale(cam.r, nx * cam.aspect / cam.k), scale(cam.u, ny / cam.k))));
    if (dir[1] >= -1e-4) return null;
    var t = -cam.eye[1] / dir[1];
    return add(cam.eye, scale(dir, t));
}
/** Tray fitted to the visible floor between the header (topPx) and the controls (bottomPx). */
function fitTray(cam, topPx, bottomPx) {
    var topNy = 1 - 2 * topPx / cam.h, botNy = -1 + 2 * bottomPx / cam.h;
    var a = groundAt(cam, -0.94, topNy), b = groundAt(cam, 0.94, topNy), c = groundAt(cam, -0.94, botNy), e = groundAt(cam, 0.94, botNy);
    if (!a || !b || !c || !e) return makeTray(5, 3);
    var m = 0.55;
    var minX = Math.max(a[0], c[0]) + m, maxX = Math.min(b[0], e[0]) - m;
    var minZ = a[2] + m, maxZ = Math.min(c[2], e[2]) - m;
    var halfW = Math.max(2.2, (maxX - minX) / 2), halfD = Math.max(1.6, (maxZ - minZ) / 2);
    return { minX: -halfW, maxX: halfW, minZ: (minZ + maxZ) / 2 - halfD, maxZ: (minZ + maxZ) / 2 + halfD, ceiling: 7 };
}
