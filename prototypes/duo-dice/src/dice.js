import * as THREE from 'three';
import { RoundedBoxGeometry } from 'three/examples/jsm/geometries/RoundedBoxGeometry.js';
import { RoomEnvironment } from 'three/examples/jsm/environments/RoomEnvironment.js';
import * as CANNON from 'cannon-es';
import { toonRamp, toonMaterial, outlineFor, toonFace, paintedTable, createToonFx, createSpeedLines, SKINS, SHAPES, skinTexture, skinPreview, makeEars } from './toon.js';

const $ = (id) => document.getElementById(id);
const rand = (a, b) => a + Math.random() * (b - a);
const clamp = (v, a, b) => Math.max(a, Math.min(b, v));

// ---------- Duo mode ----------
// index.html?duo=host|guest&hn=Name&gn=Name runs inside Valkyr Duo: each screen throws only its own die,
// the app relays throws and the host's referee decides the round (see opennow-duo dice.rs).
const QS = new URLSearchParams(location.search);
const DUO = ['host', 'guest'].includes(QS.get('duo')) ? QS.get('duo') : null;
const OTHER = DUO === 'host' ? 'guest' : 'host';
// index.html?pick=1&look=skin.shape.faces: profile picker (one die, only the dice panel).
const PICK = !DUO && QS.get('pick') === '1';
// index.html?try=1&look=...: "Probar" from the app's die picker (one die, throw it as often as you like).
const TRY = !DUO && !PICK && QS.get('try') === '1';
// index.html?shot=1&look=...: just the die on a transparent page, for the app's die thumbnails.
const SHOT = !DUO && !PICK && !TRY && QS.get('shot') === '1';
const SOLO = PICK || TRY || SHOT;
const cleanName = (v, def) => (v || '').replace(/[<>]/g, '').trim().slice(0, 24) || def;

// ---------- Players ----------
const PLAYERS = {
  host: { name: cleanName(QS.get('hn'), 'Anfitrión'), article: '', color: '#38bdf8', pip: '#0c4a6e', side: -1 },
  guest: { name: cleanName(QS.get('gn'), 'Invitada'), article: '', color: '#ff4d7d', pip: '#9f1239', side: 1 },
};
PLAYERS.host.article = QS.get('hn') ? `a ${PLAYERS.host.name}` : 'al anfitrión';
PLAYERS.guest.article = QS.get('gn') ? `a ${PLAYERS.guest.name}` : 'a la invitada';

// ---------- Sound (generated, no files) ----------
let ctx = null;
function audio() {
  if (!$('sound').checked) return null;
  try { ctx = ctx || new (window.AudioContext || window.webkitAudioContext)(); if (ctx.state === 'suspended') ctx.resume(); return ctx; } catch (e) { return null; }
}
let noiseBuf = null;
function noise(c) {
  if (noiseBuf) return noiseBuf;
  noiseBuf = c.createBuffer(1, c.sampleRate * 0.5, c.sampleRate);
  const d = noiseBuf.getChannelData(0);
  for (let i = 0; i < d.length; i++) d[i] = Math.random() * 2 - 1;
  return noiseBuf;
}
function env(c, node, t, peak, attack, release) {
  const g = c.createGain();
  g.gain.setValueAtTime(0.0001, t); g.gain.exponentialRampToValueAtTime(peak, t + attack); g.gain.exponentialRampToValueAtTime(0.0001, t + attack + release);
  node.connect(g).connect(c.destination); return g;
}
// A die hitting felt/wood: filtered click + body thump, louder for harder hits.
function knock(strength, onTable) {
  const c = audio(); if (!c) return;
  const t = c.currentTime, v = clamp(strength, 0, 1);
  const src = c.createBufferSource(); src.buffer = noise(c);
  const bp = c.createBiquadFilter(); bp.type = 'bandpass'; bp.frequency.value = onTable ? rand(1700, 2500) : rand(2800, 4000); bp.Q.value = 1.5;
  src.connect(bp); env(c, bp, t, 0.55 * v + 0.02, 0.002, 0.07); src.start(t); src.stop(t + 0.1);
  if (onTable && v > 0.2) {
    const o = c.createOscillator(); o.frequency.setValueAtTime(rand(120, 160), t); o.frequency.exponentialRampToValueAtTime(55, t + 0.1);
    env(c, o, t, 0.4 * v, 0.004, 0.12); o.start(t); o.stop(t + 0.15);
  }
}
function whoosh(power) {
  const c = audio(); if (!c) return;
  const t = c.currentTime, src = c.createBufferSource(); src.buffer = noise(c);
  const f = c.createBiquadFilter(); f.type = 'bandpass'; f.Q.value = 0.8;
  f.frequency.setValueAtTime(400, t); f.frequency.exponentialRampToValueAtTime(1800 + power * 1600, t + 0.22);
  src.connect(f); env(c, f, t, 0.18 + power * 0.2, 0.05, 0.25); src.start(t); src.stop(t + 0.35);
}
function settleTick(who) {
  const c = audio(); if (!c) return;
  const t = c.currentTime, o = c.createOscillator(); o.type = 'triangle';
  o.frequency.setValueAtTime(who === 'host' ? 660 : 587, t); o.frequency.exponentialRampToValueAtTime(who === 'host' ? 880 : 784, t + 0.08);
  env(c, o, t, 0.16, 0.005, 0.22); o.start(t); o.stop(t + 0.3);
}
function chime(win) {
  const c = audio(); if (!c) return;
  const notes = win ? [523.25, 659.25, 783.99, 1046.5, 1318.5] : [392, 311];
  notes.forEach((f, i) => {
    const t = c.currentTime + 0.05 + i * (win ? 0.075 : 0.18);
    for (const [mult, gain] of [[1, 0.18], [2, 0.05]]) {
      const o = c.createOscillator(); o.type = 'sine'; o.frequency.value = f * mult;
      env(c, o, t, gain, 0.01, win ? 0.8 : 0.5); o.start(t); o.stop(t + 0.9);
    }
  });
}
// Vibration only after the player touched the page, never in the profile picker, and at most every 120 ms,
// so a die stuck against a wall can never make the phone buzz without end.
let buzzAt = 0;
const buzz = (ms) => {
  if (PICK || SHOT) return;
  const now = performance.now();
  if (now - buzzAt < 120) return;
  if (navigator.userActivation && !navigator.userActivation.hasBeenActive) return;
  buzzAt = now;
  try { navigator.vibrate && navigator.vibrate(ms); } catch (e) { /* not allowed here */ }
};

// ---------- Renderer / scene ----------
const host = $('table');
let renderer;
try {
  renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
} catch (e) {
  $('fallback').hidden = false;
  throw e;
}
renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
renderer.shadowMap.enabled = true;
renderer.shadowMap.type = THREE.PCFSoftShadowMap;
renderer.toneMapping = THREE.ACESFilmicToneMapping;
renderer.toneMappingExposure = 1.05;
renderer.outputColorSpace = THREE.SRGBColorSpace;
host.appendChild(renderer.domElement);

const scene = new THREE.Scene();
scene.background = new THREE.Color('#0b0e17');
const pmrem = new THREE.PMREMGenerator(renderer);
scene.environment = pmrem.fromScene(new RoomEnvironment(), 0.04).texture;
scene.environmentIntensity = 0.45;

const camera = new THREE.PerspectiveCamera(36, 16 / 9, 0.1, 100);
const camHome = new THREE.Vector3(0, 10.5, 9.2);
const lookHome = new THREE.Vector3(0, 0, 0.2);
camera.position.copy(camHome);
const look = lookHome.clone();

scene.add(new THREE.HemisphereLight('#bcd2ff', '#1a1020', 0.55));
const sun = new THREE.DirectionalLight('#fff4e6', 2.4);
sun.position.set(-4, 12, 6);
sun.castShadow = true;
sun.shadow.mapSize.set(2048, 2048);
sun.shadow.camera.left = -10; sun.shadow.camera.right = 10; sun.shadow.camera.top = 10; sun.shadow.camera.bottom = -10;
sun.shadow.radius = 5; sun.shadow.bias = -0.0004;
scene.add(sun);

function feltTexture() {
  const c = document.createElement('canvas'); c.width = c.height = 1024;
  const g = c.getContext('2d');
  const grad = g.createRadialGradient(512, 512, 60, 512, 512, 560);
  grad.addColorStop(0, '#22305a'); grad.addColorStop(0.6, '#151d35'); grad.addColorStop(1, '#0b0e17');
  g.fillStyle = grad; g.fillRect(0, 0, 1024, 1024);
  for (let i = 0; i < 26000; i++) { g.fillStyle = `rgba(255,255,255,${Math.random() * 0.025})`; g.fillRect(Math.random() * 1024, Math.random() * 1024, 1.2, 1.2); }
  const t = new THREE.CanvasTexture(c); t.colorSpace = THREE.SRGBColorSpace; return t;
}
let style = 'toon';
const ramp = toonRamp();
const tableMats = { real: new THREE.MeshStandardMaterial({ map: feltTexture(), roughness: 0.95 }), toon: new THREE.MeshToonMaterial({ map: paintedTable(), gradientMap: ramp }) };
const table = new THREE.Mesh(new THREE.PlaneGeometry(40, 40), tableMats.toon);
table.rotation.x = -Math.PI / 2; table.receiveShadow = true; scene.add(table);

// Glowing tray outline that follows the play area.
const trayLine = new THREE.LineLoop(new THREE.BufferGeometry(), new THREE.LineBasicMaterial({ color: '#2f3d66', transparent: true, opacity: 0.8 }));
trayLine.position.y = 0.005; scene.add(trayLine);

const halo = new THREE.Mesh(new THREE.RingGeometry(0.92, 1.0, 96), new THREE.MeshBasicMaterial({ color: '#f5a524', transparent: true, opacity: 0, depthWrite: false }));
halo.rotation.x = -Math.PI / 2; halo.position.y = 0.01; scene.add(halo);

// ---------- Effects: sparks/confetti, shockwaves, charge aura ----------
const MAX_P = 900;
const pGeo = new THREE.BufferGeometry();
const pPos = new Float32Array(MAX_P * 3), pCol = new Float32Array(MAX_P * 3);
pGeo.setAttribute('position', new THREE.BufferAttribute(pPos, 3));
pGeo.setAttribute('color', new THREE.BufferAttribute(pCol, 3));
const dot = (() => { const c = document.createElement('canvas'); c.width = c.height = 64; const g = c.getContext('2d'); const r = g.createRadialGradient(32, 32, 0, 32, 32, 32); r.addColorStop(0, 'rgba(255,255,255,1)'); r.addColorStop(0.4, 'rgba(255,255,255,.6)'); r.addColorStop(1, 'rgba(255,255,255,0)'); g.fillStyle = r; g.fillRect(0, 0, 64, 64); return new THREE.CanvasTexture(c); })();
const points = new THREE.Points(pGeo, new THREE.PointsMaterial({ size: 0.16, map: dot, vertexColors: true, transparent: true, depthWrite: false, blending: THREE.AdditiveBlending }));
points.frustumCulled = false; scene.add(points);
const parts = [];
const tmpColor = new THREE.Color();
function burst(pos, color, count, speed, up = 1, life = 0.7, gravity = 9, always = false) {
  if (style === 'toon' && !always) return;
  for (let i = 0; i < count && parts.length < MAX_P; i++) {
    const a = Math.random() * Math.PI * 2, s = speed * rand(0.4, 1);
    parts.push({ x: pos.x, y: pos.y, z: pos.z, vx: Math.cos(a) * s, vy: rand(0.4, 1) * speed * up, vz: Math.sin(a) * s, life: life * rand(0.6, 1), max: life, c: new THREE.Color(Array.isArray(color) ? color[i % color.length] : color), g: gravity });
  }
}
function updateParticles(dt) {
  for (let i = parts.length - 1; i >= 0; i--) {
    const p = parts[i]; p.life -= dt;
    if (p.life <= 0 || p.y < -0.2) { parts.splice(i, 1); continue; }
    p.vy -= p.g * dt; p.x += p.vx * dt; p.y += p.vy * dt; p.z += p.vz * dt;
    if (p.y < 0.02) { p.y = 0.02; p.vy *= -0.3; p.vx *= 0.7; p.vz *= 0.7; }
  }
  for (let i = 0; i < MAX_P; i++) {
    const p = parts[i];
    if (p) { pPos[i * 3] = p.x; pPos[i * 3 + 1] = p.y; pPos[i * 3 + 2] = p.z; const k = p.life / p.max; tmpColor.copy(p.c).multiplyScalar(k); pCol[i * 3] = tmpColor.r; pCol[i * 3 + 1] = tmpColor.g; pCol[i * 3 + 2] = tmpColor.b; }
    else { pPos[i * 3 + 1] = -10; }
  }
  pGeo.attributes.position.needsUpdate = true; pGeo.attributes.color.needsUpdate = true;
}
const waves = [];
function shockwave(pos, color, strength) {
  const m = new THREE.Mesh(new THREE.RingGeometry(0.5, 0.58, 64), new THREE.MeshBasicMaterial({ color, transparent: true, opacity: 0.7 * strength, depthWrite: false, blending: THREE.AdditiveBlending }));
  m.rotation.x = -Math.PI / 2; m.position.set(pos.x, 0.015, pos.z); scene.add(m);
  waves.push({ m, t: 0, max: 0.45 + strength * 0.3, grow: 2 + strength * 3 });
}
function updateWaves(dt) {
  for (let i = waves.length - 1; i >= 0; i--) {
    const w = waves[i]; w.t += dt; const k = w.t / w.max;
    w.m.scale.setScalar(1 + k * w.grow); w.m.material.opacity *= 0.92;
    if (k >= 1) { scene.remove(w.m); w.m.geometry.dispose(); w.m.material.dispose(); waves.splice(i, 1); }
  }
}
let shake = 0;

// ---------- Physics world with a tray that fits the screen ----------
const world = new CANNON.World({ gravity: new CANNON.Vec3(0, -32, 0), allowSleep: true });
world.broadphase = new CANNON.SAPBroadphase(world);
world.solver.iterations = 14;
const feltMat = new CANNON.Material('felt'), wallMat = new CANNON.Material('wall'), diceMat = new CANNON.Material('dice');
world.addContactMaterial(new CANNON.ContactMaterial(feltMat, diceMat, { friction: 0.28, restitution: 0.32 }));
world.addContactMaterial(new CANNON.ContactMaterial(wallMat, diceMat, { friction: 0.05, restitution: 0.55 }));
world.addContactMaterial(new CANNON.ContactMaterial(diceMat, diceMat, { friction: 0.2, restitution: 0.45 }));
const floor = new CANNON.Body({ mass: 0, material: feltMat, shape: new CANNON.Plane() });
floor.quaternion.setFromEuler(-Math.PI / 2, 0, 0); world.addBody(floor);
const walls = [0, 1, 2, 3, 4].map(() => { const w = new CANNON.Body({ mass: 0, material: wallMat, shape: new CANNON.Plane() }); world.addBody(w); return w; });
const tray = { minX: -6, maxX: 6, minZ: -3.5, maxZ: 3.5, portrait: false };

// Where a screen point lands on the table.
const ray = new THREE.Raycaster(), ground = new THREE.Plane(new THREE.Vector3(0, 1, 0), 0), hit = new THREE.Vector3();
function groundAt(nx, ny) { ray.setFromCamera(new THREE.Vector2(nx, ny), camera); return ray.ray.intersectPlane(ground, hit) ? hit.clone() : null; }

function placeWalls() {
  const cx = (tray.minX + tray.maxX) / 2, cz = (tray.minZ + tray.maxZ) / 2;
  walls[0].position.set(tray.maxX, 0, cz); walls[0].quaternion.setFromEuler(0, -Math.PI / 2, 0);
  walls[1].position.set(tray.minX, 0, cz); walls[1].quaternion.setFromEuler(0, Math.PI / 2, 0);
  walls[2].position.set(cx, 0, tray.maxZ); walls[2].quaternion.setFromEuler(0, Math.PI, 0);
  walls[3].position.set(cx, 0, tray.minZ); walls[3].quaternion.setFromEuler(0, 0, 0);
  walls[4].position.set(cx, 7, cz); walls[4].quaternion.setFromEuler(Math.PI / 2, 0, 0); // ceiling
  trayLine.geometry.setFromPoints([new THREE.Vector3(tray.minX - 0.5, 0, tray.minZ - 0.5), new THREE.Vector3(tray.maxX + 0.5, 0, tray.minZ - 0.5), new THREE.Vector3(tray.maxX + 0.5, 0, tray.maxZ + 0.5), new THREE.Vector3(tray.minX - 0.5, 0, tray.maxZ + 0.5)]);
}

placeWalls(); // default tray until the page has a real size

// Returns false (and keeps the last good layout) while the page has no real size yet: an Android WebView
// in a dialog first lays out at a height near 0, and a tray built from that traps the dice in the walls.
function layoutTray() {
  const w = host.clientWidth, h = host.clientHeight, aspect = w / h;
  if (!(w >= 120 && h >= 160)) return false;
  tray.portrait = aspect < 1;
  // Portrait looks down more steeply so the narrow screen still holds a usable tray.
  if (tray.portrait) { camHome.set(0, 16, 4.2); camera.fov = 46; } else { camHome.set(0, 10.5, 9.2); camera.fov = 36; }
  camera.aspect = aspect; camera.position.copy(camHome); camera.lookAt(lookHome); camera.updateProjectionMatrix(); camera.updateMatrixWorld();
  // Keep dice clear of the title/cards on top and the buttons/banner at the bottom.
  let topNy = 1 - 2 * (tray.portrait ? 190 : 140) / h, botNy = -1 + 2 * (tray.portrait ? 240 : 170) / h;
  if (topNy - botNy < 0.4) { topNy = 0.6; botNy = -0.6; } // too short for the margins: use the middle of the screen
  const corners = [groundAt(-0.94, topNy), groundAt(0.94, topNy), groundAt(-0.94, botNy), groundAt(0.94, botNy)];
  if (corners.some((c) => !c)) return false;
  const m = 0.55;
  const next = {
    minX: Math.max(corners[0].x, corners[2].x) + m, maxX: Math.min(corners[1].x, corners[3].x) - m,
    minZ: corners[0].z + m, maxZ: Math.min(corners[2].z, corners[3].z) - m,
  };
  if (!(next.maxX - next.minX > 2.4 && next.maxZ - next.minZ > 2.4)) return false;
  Object.assign(tray, next);
  placeWalls();
  // Pull back in any die that is now outside.
  for (const d of Object.values(dice || {})) {
    const p = d.body.position;
    if (p.x < tray.minX || p.x > tray.maxX || p.z < tray.minZ || p.z > tray.maxZ) { p.x = clamp(p.x, tray.minX + 0.6, tray.maxX - 0.6); p.z = clamp(p.z, tray.minZ + 0.6, tray.maxZ - 0.6); p.y = 1.5; d.body.wakeUp(); }
  }
  return true;
}

// ---------- Dice ----------
const FACE_VALUES = [3, 4, 1, 6, 2, 5]; // +x, -x, +y, -y, +z, -z
const LOCAL_NORMALS = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]].map((n) => new CANNON.Vec3(...n));
const PIP_LAYOUT = { 1: [[0.5, 0.5]], 2: [[0.27, 0.27], [0.73, 0.73]], 3: [[0.27, 0.27], [0.5, 0.5], [0.73, 0.73]], 4: [[0.27, 0.27], [0.73, 0.27], [0.27, 0.73], [0.73, 0.73]], 5: [[0.27, 0.27], [0.73, 0.27], [0.5, 0.5], [0.27, 0.73], [0.73, 0.73]], 6: [[0.27, 0.25], [0.73, 0.25], [0.27, 0.5], [0.73, 0.5], [0.27, 0.75], [0.73, 0.75]] };
function faceTexture(value, pipColor) {
  const S = 256, c = document.createElement('canvas'); c.width = c.height = S;
  const g = c.getContext('2d');
  const bg = g.createLinearGradient(0, 0, S, S); bg.addColorStop(0, '#fbfaf6'); bg.addColorStop(1, '#ebe8df');
  g.fillStyle = bg; g.fillRect(0, 0, S, S);
  const r = value === 1 ? 30 : 22;
  for (const [x, y] of PIP_LAYOUT[value]) {
    const cx = x * S, cy = y * S;
    g.fillStyle = 'rgba(255,255,255,0.9)'; g.beginPath(); g.arc(cx + 1.5, cy + 2, r + 1.5, 0, Math.PI * 2); g.fill();
    const pg = g.createRadialGradient(cx - r * 0.35, cy - r * 0.35, r * 0.1, cx, cy, r);
    pg.addColorStop(0, pipColor); pg.addColorStop(1, '#05070d');
    g.fillStyle = pg; g.beginPath(); g.arc(cx, cy, r, 0, Math.PI * 2); g.fill();
  }
  const t = new THREE.CanvasTexture(c); t.colorSpace = THREE.SRGBColorSpace; t.anisotropy = 8; return t;
}

const GEOS = Object.fromEntries(Object.entries(SHAPES).map(([k, v]) => [k, new RoundedBoxGeometry(1, 1, 1, 6, v.radius)]));
const geo = GEOS.redondo;
let dice = null;
function makeDie(who) {
  const p = PLAYERS[who];
  const glow = new THREE.Color(p.color);
  const mats = FACE_VALUES.map((v) => new THREE.MeshPhysicalMaterial({ map: faceTexture(v, p.pip), roughness: 0.32, clearcoat: 0.7, clearcoatRoughness: 0.18, emissive: glow, emissiveIntensity: 0 }));
  const toonMats = FACE_VALUES.map((v) => toonMaterial(toonFace(v, p.color), ramp, '#ffffff', 0.5));
  const group = new THREE.Group(); scene.add(group);
  const mesh = new THREE.Mesh(geo, toonMats); mesh.castShadow = true; group.add(mesh);
  const outline = outlineFor(geo, 1.09); mesh.add(outline);
  const aura = new THREE.Mesh(new THREE.RingGeometry(0.78, 0.83, 64), new THREE.MeshBasicMaterial({ color: p.color, transparent: true, opacity: 0, depthWrite: false, blending: THREE.AdditiveBlending, side: THREE.DoubleSide }));
  scene.add(aura);
  const body = new CANNON.Body({ mass: 1, material: diceMat, shape: new CANNON.Box(new CANNON.Vec3(0.5, 0.5, 0.5)), linearDamping: 0.1, angularDamping: 0.12, sleepSpeedLimit: 0.15, sleepTimeLimit: 0.35 });
  body.quaternion.setFromEuler(0, rand(0, 6.28), 0);
  world.addBody(body);
  const d = { who, labels: FACE_VALUES, target: null, group, mesh, mats, toonMats, outline, squash: 0, aura, body, status: 'ready', value: null, chargeAt: 0, flash: 0, label: $(`float-${who}`) };
  let lastKnock = 0;
  body.addEventListener('collide', (e) => {
    const v = Math.abs(e.contact.getImpactVelocityAlongNormal());
    const now = performance.now();
    if (v < 1.1 || now - lastKnock < 35 || d.status === 'charging') return;
    lastKnock = now;
    const onTable = e.body === floor, s = clamp(v / 14, 0, 1);
    knock(s, onTable);
    d.flash = Math.max(d.flash, s * 1.6);
    const at = { x: body.position.x, y: Math.max(0.1, body.position.y - 0.45), z: body.position.z };
    burst(at, [p.color, '#ffffff', '#ffd166'], Math.round(6 + s * 28), 2 + s * 5, 0.9, 0.55);
    if (style === 'toon') { fx.impact(at, p.color, s); d.squash = Math.max(d.squash, s); }
    if (s > 0.35) { shockwave(at, p.color, s); shake = Math.min(0.25, shake + s * 0.18); if (d.status === 'rolling') buzz(Math.round(8 + s * 22)); }
  });
  return d;
}
dice = { host: makeDie('host'), guest: makeDie('guest') };
function placeAtSide(d) {
  const side = PLAYERS[d.who].side, cx = (tray.minX + tray.maxX) / 2;
  d.body.position.set(side < 0 ? tray.minX + 1 : tray.maxX - 1, 0.5, tray.portrait ? (side < 0 ? tray.maxZ - 1.2 : tray.minZ + 1.2) : rand(-0.8, 0.8));
  if (tray.portrait) d.body.position.x = cx + side * Math.min(2, (tray.maxX - tray.minX) / 2 - 1);
  // Profile picker: the one die sits in the middle of the visible top half, above the panel.
  if (PICK && d.who === 'host') d.body.position.set(cx, 0.5, tray.minZ + (tray.maxZ - tray.minZ) * 0.28);
  // Try: one die, thrown from the bottom (portrait) or the left (landscape) across the whole table.
  if (TRY && d.who === 'host') d.body.position.set(tray.portrait ? cx : tray.minX + 1.4, 0.5, tray.portrait ? tray.maxZ - 1.2 : (tray.minZ + tray.maxZ) / 2);
}

function topIndex(body) {
  let best = -2, index = 0;
  LOCAL_NORMALS.forEach((n, i) => { const w = body.quaternion.vmult(n); if (w.y > best) { best = w.y; index = i; } });
  return { index, flat: best > 0.93 };
}
function topFace(body, labels = FACE_VALUES) {
  const t = topIndex(body);
  return { value: labels[t.index], index: t.index, flat: t.flat };
}

// ---------- Forced results (Duo) ----------
// The value of a Duo throw is decided when it is launched and must show on both screens, whose physics
// differ. A die can be relabelled with any of the 24 rotations of a real die (opposite faces still add
// to 7): before the throw we predict which face lands up and relabel so that face carries the value.
const ROTATIONS = (() => {
  const out = [], perms = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
  for (const pm of perms) for (let sg = 0; sg < 8; sg++) {
    const m = [[0, 0, 0], [0, 0, 0], [0, 0, 0]];
    pm.forEach((c, r) => { m[r][c] = (sg >> r) & 1 ? -1 : 1; });
    const det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if (det === 1) out.push(m);
  }
  return out;
})();
const NORMAL_ARRAYS = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]];
function labelsFor(faceIndex, value) {
  const options = ROTATIONS.map((m) => NORMAL_ARRAYS.map((n) => {
    // label of face n = original label of R^T n
    const r = [0, 1, 2].map((c) => m[0][c] * n[0] + m[1][c] * n[1] + m[2][c] * n[2]);
    return FACE_VALUES[NORMAL_ARRAYS.findIndex((k) => k[0] === r[0] && k[1] === r[1] && k[2] === r[2])];
  })).filter((l) => l[faceIndex] === value);
  return options[Math.floor(Math.random() * options.length)] || FACE_VALUES;
}
function relabel(d, labels) { d.labels = labels; assignMats(d); }
function assignMats(d) {
  const set = style === 'toon' ? d.toonMats : d.mats;
  d.mesh.material = d.labels.map((v) => set[FACE_VALUES.indexOf(v)]);
}
// Same world, walls and die, simulated ahead with the same fixed step; the other die is left out.
function predictTop(d) {
  const w = new CANNON.World({ gravity: world.gravity.clone(), allowSleep: true });
  w.solver.iterations = world.solver.iterations;
  for (const cm of world.contactmaterials) w.addContactMaterial(cm);
  for (const b of [floor, ...walls]) { const c = new CANNON.Body({ mass: 0, material: b.material, shape: new CANNON.Plane() }); c.position.copy(b.position); c.quaternion.copy(b.quaternion); w.addBody(c); }
  const src = d.body;
  const b = new CANNON.Body({ mass: 1, material: diceMat, shape: new CANNON.Box(new CANNON.Vec3(0.5, 0.5, 0.5)), linearDamping: src.linearDamping, angularDamping: src.angularDamping, sleepSpeedLimit: src.sleepSpeedLimit, sleepTimeLimit: src.sleepTimeLimit });
  b.position.copy(src.position); b.quaternion.copy(src.quaternion); b.velocity.copy(src.velocity); b.angularVelocity.copy(src.angularVelocity);
  w.addBody(b);
  for (let i = 0; i < 120 * 8; i++) {
    w.step(1 / 120);
    if (i > 72 && (b.sleepState === CANNON.Body.SLEEPING || (b.velocity.length() < 0.05 && b.angularVelocity.length() < 0.05))) break;
  }
  return topIndex(b).index;
}

// ---------- Throw interaction ----------
// In landscape each player throws from their side; in portrait the host throws from the bottom, the guest from the top.
function handPos(d, t, power) {
  const side = PLAYERS[d.who].side, j = 0.06 + power * 0.14;
  const cx = (tray.minX + tray.maxX) / 2, cz = (tray.minZ + tray.maxZ) / 2;
  const base = tray.portrait
    ? new CANNON.Vec3(cx + side * 1.2, 3.2, side < 0 ? tray.maxZ - 1.4 : tray.minZ + 1.4)
    : new CANNON.Vec3(side < 0 ? tray.minX + 1.4 : tray.maxX - 1.4, 3.2, cz);
  return new CANNON.Vec3(base.x + Math.sin(t * 41) * j, base.y + Math.sin(t * 33) * j + power * 0.4, base.z + Math.cos(t * 37) * j);
}
let result = null, tie = false;
const powerOf = (d) => clamp((performance.now() - d.chargeAt) / 1300, 0.2, 1);

function press(who, remote = false) {
  const d = dice[who];
  if (TRY && who === 'host' && d.status === 'settled') { d.status = 'ready'; d.value = null; }
  if (d.status !== 'ready' || result || tie) return;
  if (DUO && !remote && (who !== DUO || !duo.round)) return;
  audio();
  d.status = 'charging'; d.chargeAt = performance.now();
  d.body.type = CANNON.Body.KINEMATIC; d.body.velocity.setZero(); d.body.angularVelocity.set(rand(-6, 6), rand(-6, 6), rand(-6, 6));
  d.body.wakeUp(); d.label.classList.remove('show');
  ui();
}
function release(who, remote = null) {
  const d = dice[who];
  if (d.status !== 'charging') return;
  if (DUO && !remote && who !== DUO) return;
  const power = remote && Number.isFinite(remote.power) ? clamp(remote.power, 0.2, 1) : powerOf(d), side = PLAYERS[who].side;
  const width = tray.portrait ? tray.maxZ - tray.minZ : tray.maxX - tray.minX;
  const speed = (2.5 + power * 4.5) * clamp(width / 11, 0.55, 1.2);
  d.body.type = CANNON.Body.DYNAMIC; d.body.updateMassProperties();
  if (tray.portrait) d.body.velocity.set(rand(-1.5, 1.5), rand(1, 3) + power * 3, side < 0 ? -speed : speed);
  else d.body.velocity.set(-side * speed, rand(1, 3) + power * 3, rand(-2, 2));
  const spin = 10 + power * 22;
  d.body.angularVelocity.set(rand(-spin, spin), rand(-spin, spin), rand(-spin, spin));
  d.body.wakeUp();
  d.status = 'rolling'; d.value = null; d.thrownAt = performance.now();
  if (DUO) {
    d.target = remote ? remote.value : 1 + Math.floor(Math.random() * 6);
    relabel(d, labelsFor(predictTop(d), d.target));
    if (!remote) duoPost({ op: 'throw', round: duo.round, value: d.target, launch: { power } });
  }
  whoosh(power); buzz(15);
  if (style === 'toon') { proj.set(d.body.position.x, d.body.position.y, d.body.position.z).project(camera); speed2d.burst((proj.x * 0.5 + 0.5) * host.clientWidth, (-proj.y * 0.5 + 0.5) * host.clientHeight, '#ffffff'); }
  burst(d.body.position, [PLAYERS[who].color, '#ffffff'], Math.round(10 + power * 20), 2 + power * 3, 0.5, 0.45, 2);
  ui();
}

// ---------- Cartoon helpers ----------
const fx = createToonFx(scene, camera);
const speed2d = createSpeedLines($('fx2d'));
const Z = new THREE.Vector3(0, 0, 1), UP = new THREE.Vector3(0, 1, 0), vtmp = new THREE.Vector3(), qAlign = new THREE.Quaternion(), qInv = new THREE.Quaternion(), qBody = new THREE.Quaternion();
// Stretch along the direction of travel, squash on hard landings: classic 2D animation, applied to a rigid die.
function applyTransform(d, dt) {
  d.group.position.set(d.body.position.x, d.body.position.y, d.body.position.z);
  qBody.set(d.body.quaternion.x, d.body.quaternion.y, d.body.quaternion.z, d.body.quaternion.w);
  let sAmt = 1;
  if (style === 'toon') {
    d.squash = Math.max(0, d.squash - dt * 6);
    if (d.squash > 0.02) { vtmp.copy(UP); sAmt = 1 - 0.28 * d.squash; }
    else { vtmp.set(d.body.velocity.x, d.body.velocity.y, d.body.velocity.z); const sp = vtmp.length(); sAmt = 1 + clamp((sp - 3) * 0.025, 0, 0.3); if (sp > 0.01) vtmp.divideScalar(sp); else vtmp.copy(UP); }
  }
  if (sAmt === 1) { d.group.quaternion.identity(); d.group.scale.set(1, 1, 1); d.mesh.quaternion.copy(qBody); return; }
  qAlign.setFromUnitVectors(Z, vtmp);
  d.group.quaternion.copy(qAlign);
  const side = 1 / Math.sqrt(sAmt); d.group.scale.set(side, side, sAmt);
  d.mesh.quaternion.copy(qInv.copy(qAlign).invert().multiply(qBody));
}
function setStyle(next) {
  style = next;
  const toon = style === 'toon';
  for (const d of Object.values(dice)) { assignMats(d); d.outline.visible = toon; if (d.ears) d.ears.visible = toon && !!SKINS[looks[d.who].skin].ears; }
  table.material = overGame ? shadowCatcher : (toon ? tableMats.toon : tableMats.real);
  trayLine.visible = !toon;
  renderer.toneMapping = toon ? THREE.NoToneMapping : THREE.ACESFilmicToneMapping;
  scene.environmentIntensity = toon ? 0 : 0.45;
  sun.intensity = toon ? 2.8 : 2.4; sun.shadow.radius = toon ? 1.5 : 5;
  points.material.blending = toon ? THREE.NormalBlending : THREE.AdditiveBlending; points.material.size = toon ? 0.22 : 0.16; points.material.map = dot; points.material.needsUpdate = true;
  scene.traverse((o) => { if (o.material && !Array.isArray(o.material)) o.material.needsUpdate = true; else if (Array.isArray(o.material)) o.material.forEach((m) => (m.needsUpdate = true)); });
  document.documentElement.dataset.look = style;
  for (const b of document.querySelectorAll('[data-style]')) b.setAttribute('aria-pressed', String(b.dataset.style === style));
  if (!toon) fx.clearTrails();
}
for (const b of document.querySelectorAll('[data-style]')) b.addEventListener('click', () => setStyle(b.dataset.style));

// ---------- Dice looks: each player picks skin, shape and faces ----------
const LOOK_DEFAULTS = { host: { skin: 'marfil', shape: 'redondo', faces: 'puntos' }, guest: { skin: 'marfil', shape: 'redondo', faces: 'puntos' } };
const looks = {};
const FACE_STYLES = ['puntos', 'numeros'];
// Keeps only known ids, so a look from the network or the URL can never break the scene.
function cleanLook(raw) {
  const out = {};
  if (!raw || typeof raw !== 'object') return out;
  if (SKINS[raw.skin]) out.skin = raw.skin;
  if (SHAPES[raw.shape]) out.shape = raw.shape;
  if (FACE_STYLES.includes(raw.faces)) out.faces = raw.faces;
  return out;
}
// In Duo (and in the profile picker) each player's die comes from their profile: ?look=skin.shape.faces.
const QS_LOOK = (() => { const [skin, shape, faces] = (QS.get('look') || '').split('.'); return cleanLook({ skin, shape, faces }); })();
for (const who of ['host', 'guest']) {
  looks[who] = { ...LOOK_DEFAULTS[who] };
  if (DUO || SOLO) continue;
  try { const saved = JSON.parse(localStorage.getItem(`valkyr-dice-${who}`) || 'null'); if (saved && SKINS[saved.skin] && SHAPES[saved.shape]) Object.assign(looks[who], saved); } catch (e) { /* storage unavailable */ }
}
if (DUO) Object.assign(looks[DUO], QS_LOOK);
if (SOLO) Object.assign(looks.host, QS_LOOK);
function applyLook(who) {
  const d = dice[who], look = looks[who], def = SKINS[look.skin], color = PLAYERS[who].color;
  d.toonMats.forEach((m, i) => { if (m.map) m.map.dispose(); m.map = skinTexture(look.skin, FACE_VALUES[i], color, look.faces); m.userData.rim.value.set(def.rim || color); m.userData.rimStrength.value = def.rim ? 0.5 : 0.8; m.needsUpdate = true; });
  d.outline.material.color.set(def.outline || color);
  d.mesh.geometry = GEOS[look.shape]; d.outline.geometry = GEOS[look.shape];
  if (!d.ears) { d.ears = makeEars(ramp); d.mesh.add(d.ears); }
  d.ears.visible = !!def.ears && style === 'toon';
  if (!DUO && !SOLO) { try { localStorage.setItem(`valkyr-dice-${who}`, JSON.stringify(look)); } catch (e) { /* storage unavailable */ } }
  if (PICK) duoPost({ op: 'pick', look: { ...look } });
  renderPicker();
}
let pickerFor = 'host';
const skinGrid = $('skin-grid');
function chip(label, pressed, onClick) { const b = document.createElement('button'); b.type = 'button'; b.className = 'chip'; b.textContent = label; b.setAttribute('aria-pressed', String(pressed)); b.addEventListener('click', onClick); return b; }
function renderPicker() {
  const look = looks[pickerFor], color = PLAYERS[pickerFor].color;
  for (const t of document.querySelectorAll('#skins [data-for]')) t.setAttribute('aria-selected', String(t.dataset.for === pickerFor));
  const shapes = $('shape-row'), faces = $('face-row');
  shapes.replaceChildren(...Object.entries(SHAPES).map(([k, v]) => chip(v.name, look.shape === k, () => { look.shape = k; applyLook(pickerFor); })));
  faces.replaceChildren(chip('Puntos', look.faces === 'puntos', () => { look.faces = 'puntos'; applyLook(pickerFor); }), chip('Números', look.faces === 'numeros', () => { look.faces = 'numeros'; applyLook(pickerFor); }));
  const groups = {};
  for (const [id, def] of Object.entries(SKINS)) (groups[def.group] ||= []).push([id, def]);
  skinGrid.replaceChildren(...Object.entries(groups).flatMap(([name, items]) => {
    const h = document.createElement('h3'); h.textContent = name;
    const row = document.createElement('div'); row.className = 'skin-row';
    for (const [id, def] of items) {
      const b = document.createElement('button'); b.type = 'button'; b.dataset.skin = id; b.setAttribute('aria-pressed', String(look.skin === id));
      const pv = skinPreview(id, color, look.faces); pv.setAttribute('aria-hidden', 'true');
      const label = document.createElement('span'); label.textContent = def.name;
      b.append(pv, label); b.addEventListener('click', () => { look.skin = id; applyLook(pickerFor); });
      row.append(b);
    }
    return [h, row];
  }));
}
for (const t of document.querySelectorAll('#skins [data-for]')) t.addEventListener('click', () => { pickerFor = t.dataset.for; renderPicker(); });
const skinsPanel = $('skins'), skinsBtn = $('skins-btn');
function toggleSkins(open) { skinsPanel.hidden = !open; skinsBtn.setAttribute('aria-expanded', String(open)); if (open) { renderPicker(); skinsPanel.querySelector('[aria-selected=true]')?.focus(); } }
skinsBtn.addEventListener('click', () => toggleSkins(skinsPanel.hidden));
$('skins-close').addEventListener('click', () => { if (PICK) { duoPost({ op: 'done', look: { ...looks.host } }); return; } toggleSkins(false); skinsBtn.focus(); });
skinsPanel.addEventListener('keydown', (e) => { if (e.key === 'Escape') { toggleSkins(false); skinsBtn.focus(); } });

// ---------- Background: own table, or transparent over the game ----------
// A stand-in game frame (sky, hills, a hero, a HUD) until the user loads a real screenshot.
function sampleGameFrame() {
  const W = 1600, H = 900, c = document.createElement('canvas'); c.width = W; c.height = H; const g = c.getContext('2d');
  const sky = g.createLinearGradient(0, 0, 0, H); sky.addColorStop(0, '#ff9a5c'); sky.addColorStop(0.45, '#c2507a'); sky.addColorStop(1, '#2b1d4f'); g.fillStyle = sky; g.fillRect(0, 0, W, H);
  g.fillStyle = '#ffe2a8'; g.beginPath(); g.arc(W * 0.7, H * 0.36, 90, 0, Math.PI * 2); g.fill();
  const hills = [['#6b3a6e', 0.55, 120], ['#45285a', 0.66, 90], ['#2a1a3d', 0.78, 70]];
  for (const [col, y, amp] of hills) { g.fillStyle = col; g.beginPath(); g.moveTo(0, H); for (let x = 0; x <= W; x += 20) g.lineTo(x, H * y + Math.sin(x * 0.004 + y * 9) * amp * 0.5 + Math.sin(x * 0.011) * amp * 0.25); g.lineTo(W, H); g.fill(); }
  g.fillStyle = '#140d22'; g.fillRect(0, H * 0.86, W, H * 0.14);
  // hero silhouette with cape
  g.fillStyle = '#0b0712'; const hx = W * 0.3, hy = H * 0.86;
  g.beginPath(); g.moveTo(hx - 40, hy); g.lineTo(hx - 70, hy - 150); g.lineTo(hx - 10, hy - 200); g.lineTo(hx + 30, hy - 150); g.lineTo(hx + 40, hy); g.fill(); g.beginPath(); g.arc(hx - 5, hy - 225, 30, 0, Math.PI * 2); g.fill();
  g.strokeStyle = '#7ef0ff'; g.lineWidth = 8; g.beginPath(); g.moveTo(hx + 30, hy - 160); g.lineTo(hx + 140, hy - 260); g.stroke();
  // HUD
  g.fillStyle = 'rgba(0,0,0,.45)'; g.fillRect(40, 40, 420, 70); g.fillStyle = '#e63946'; g.fillRect(56, 56, 300, 16); g.fillStyle = '#4cc9f0'; g.fillRect(56, 82, 220, 12);
  g.fillStyle = '#fff'; g.font = '700 28px Inter, sans-serif'; g.fillText('NIVEL 12', W - 220, 80);
  return c.toDataURL('image/jpeg', 0.85);
}
if (!DUO) $('game').style.backgroundImage = `url("${sampleGameFrame()}")`;
let overGame = false;
const shadowCatcher = new THREE.ShadowMaterial({ opacity: 0.45 });
function setBackdrop(over) {
  overGame = over;
  document.documentElement.dataset.backdrop = over ? 'game' : 'table';
  scene.background = over ? null : new THREE.Color('#0b0e17');
  renderer.setClearColor(0x000000, over ? 0 : 1);
  table.material = over ? shadowCatcher : (style === 'toon' ? tableMats.toon : tableMats.real);
  for (const b of document.querySelectorAll('[data-backdrop]')) b.setAttribute('aria-pressed', String((b.dataset.backdrop === 'game') === over));
}
for (const b of document.querySelectorAll('[data-backdrop]')) b.addEventListener('click', () => setBackdrop(b.dataset.backdrop === 'game'));
$('game-file').addEventListener('change', (e) => {
  const f = e.target.files && e.target.files[0]; if (!f) return;
  const url = URL.createObjectURL(f); $('game').style.backgroundImage = `url("${url}")`; setBackdrop(true);
});

// ---------- Loop ----------
const clock = new THREE.Clock();
let shakeSoundAt = 0, timeScale = 1;
const proj = new THREE.Vector3();
function step() {
  const realDt = Math.min(clock.getDelta(), 1 / 20), t = clock.elapsedTime;
  // Slow motion while the last die decides.
  const rolling = Object.values(dice).filter((d) => d.status === 'rolling'), settled = Object.values(dice).filter((d) => d.status === 'settled');
  let wantSlow = false;
  if (rolling.length === 1 && settled.length === 1) {
    const r = rolling[0].body; const sp = r.velocity.length() + r.angularVelocity.length() * 0.25;
    wantSlow = sp < 3.2 && sp > 0.15;
  }
  timeScale += ((wantSlow ? 0.42 : 1) - timeScale) * Math.min(1, realDt * 6);
  const dt = realDt * timeScale;

  for (const d of Object.values(dice)) {
    if (d.status === 'charging') {
      const power = powerOf(d);
      d.body.position.copy(handPos(d, t, power));
      d.body.angularVelocity.set(Math.sin(t * 7) * (4 + power * 10), 6 + power * 10, Math.cos(t * 5) * (4 + power * 10));
      if (t - shakeSoundAt > 0.09 - power * 0.04) { shakeSoundAt = t; knock(rand(0.06, 0.12) + power * 0.12, false); }
      $(`btn-${d.who}`).style.setProperty('--p', `${Math.round(power * 100)}%`);
      d.aura.position.set(d.body.position.x, d.body.position.y, d.body.position.z);
      d.aura.lookAt(camera.position); d.aura.scale.setScalar(0.9 + power * 0.35 + Math.sin(t * 18) * 0.03); d.aura.material.opacity = 0.25 + power * 0.5;
      d.flash = Math.max(d.flash, power * 0.5);
    } else d.aura.material.opacity = Math.max(0, d.aura.material.opacity - realDt * 4);
  }
  world.step(1 / 120, dt, 8);

  for (const d of Object.values(dice)) {
    applyTransform(d, realDt);
    const winnerGlow = result && result.winner === d.who ? 0.35 + Math.sin(t * 5) * 0.15 : 0;
    d.flash = Math.max(0, d.flash - realDt * 3.5);
    for (const m of d.mats) m.emissiveIntensity = Math.max(winnerGlow, d.flash * 0.6);
    for (const m of d.toonMats) { m.userData.flash.value = Math.max(winnerGlow * 0.6, d.flash * 0.5); m.userData.flashColor.value.set(PLAYERS[d.who].color); }
    if (style === 'toon') { const v = d.body.velocity.length(); fx.trail(d.who, d.status === 'rolling' && v > 3 ? new THREE.Vector3(d.body.position.x, d.body.position.y, d.body.position.z) : null, PLAYERS[d.who].color, 0.42); }
    if (d.status === 'rolling') {
      const sleeping = d.body.sleepState === CANNON.Body.SLEEPING || (performance.now() - d.thrownAt > 600 && d.body.velocity.length() < 0.05 && d.body.angularVelocity.length() < 0.05);
      if (sleeping) {
        const f = topFace(d.body, d.labels);
        // The prediction missed (the dice bumped into each other): relabel under the landing flash.
        if (f.flat && d.target && f.value !== d.target) { relabel(d, labelsFor(f.index, d.target)); f.value = d.target; }
        if (!f.flat) { d.body.wakeUp(); d.body.velocity.set(rand(-1, 1), 2.5, rand(-1, 1)); d.body.angularVelocity.set(rand(-4, 4), 0, rand(-4, 4)); }
        else { d.status = 'settled'; d.value = f.value; settleTick(d.who); buzz(10); burst(d.body.position, ['#ffffff', PLAYERS[d.who].color], 18, 1.6, 1.4, 0.7, 3); d.label.textContent = d.value; d.label.classList.add('show'); if (style === 'toon') { fx.settle(d.body.position, PLAYERS[d.who].color); d.squash = 0.6; } evaluate(); ui(); }
      }
    }
    // floating number follows its die
    proj.set(d.body.position.x, d.body.position.y + 0.9, d.body.position.z).project(camera);
    d.label.style.transform = `translate(${(proj.x * 0.5 + 0.5) * host.clientWidth}px, ${(-proj.y * 0.5 + 0.5) * host.clientHeight}px) translate(-50%, -100%)`;
  }
  updateParticles(dt);
  fx.update(realDt, t);
  speed2d.draw(realDt);
  updateWaves(realDt);
  if (SHOT) shotCamera(); else suspenseCamera(realDt, t);
  if (result) { halo.material.opacity = Math.min(0.75, halo.material.opacity + realDt * 2); halo.scale.setScalar(1.05 + Math.sin(t * 4) * 0.06); if (Math.random() < 0.25) burst({ x: halo.position.x + rand(-0.8, 0.8), y: 0.1, z: halo.position.z + rand(-0.8, 0.8) }, ['#ffd166', PLAYERS[result.winner].color], 1, 1.2, 2, 1, 1.5); }
  else halo.material.opacity = Math.max(0, halo.material.opacity - realDt * 3);
  renderer.render(scene, camera);
  requestAnimationFrame(step);
}

// Thumbnail: the die close up, three faces in view.
function shotCamera() {
  const d = dice.host;
  d.body.type = CANNON.Body.KINEMATIC; d.body.velocity.setZero(); d.body.angularVelocity.setZero();
  d.body.position.set(0, 0.5, 0); d.body.quaternion.setFromEuler(-0.12, 0.62, 0.0);
  camera.fov = 33; camera.aspect = host.clientWidth / Math.max(1, host.clientHeight); camera.updateProjectionMatrix();
  camera.position.set(0, 2.35, 2.55); camera.lookAt(0, 0.46, 0);
}
const camTarget = new THREE.Vector3(), lookTarget = new THREE.Vector3();
function suspenseCamera(dt, t) {
  const rolling = Object.values(dice).filter((d) => d.status === 'rolling');
  const other = Object.values(dice).filter((d) => d.status === 'settled');
  let focus = null;
  if (rolling.length === 1 && other.length === 1) {
    const d = rolling[0], speed = d.body.velocity.length() + d.body.angularVelocity.length() * 0.3;
    if (speed < 4.5) focus = d.body.position;
  }
  const zoom = tray.portrait ? 0.78 : 0.62;
  if (result) {
    const a = dice[result.winner].body.position, b = dice[result.loser].body.position;
    lookTarget.set(a.x * 0.7 + b.x * 0.3, 0.3, a.z * 0.7 + b.z * 0.3);
    camTarget.set(camHome.x + (lookTarget.x - camHome.x) * 0.5, camHome.y * 0.85, lookTarget.z + (camHome.z - lookHome.z) * 0.85);
  } else if (focus) {
    lookTarget.set(focus.x * 0.85, 0.3, focus.z * 0.85);
    camTarget.set(focus.x * 0.6, camHome.y * zoom, focus.z + (camHome.z - lookHome.z) * zoom);
  } else { lookTarget.copy(lookHome); camTarget.copy(camHome); }
  const k = 1 - Math.pow(0.04, dt);
  camera.position.lerp(camTarget, k); look.lerp(lookTarget, k);
  shake = Math.max(0, shake - dt * 0.9);
  camera.lookAt(look.x + Math.sin(t * 90) * shake * 0.3, look.y + Math.cos(t * 77) * shake * 0.3, look.z);
}

function evaluate() {
  const h = dice.host, g = dice.guest;
  if (TRY) { if (h.status === 'settled') { chime(true); buzz([20, 30, 40]); } ui(); return; }
  if (h.status !== 'settled' || g.status !== 'settled') return;
  if (DUO) { duoShowOutcome(); return; }
  if (h.value === g.value) {
    tie = true; chime(false); buzz([20, 60, 20]); ui();
    setTimeout(() => { tie = false; h.status = g.status = 'ready'; h.value = g.value = null; h.label.classList.remove('show'); g.label.classList.remove('show'); ui(); }, 1500);
    return;
  }
  const winner = h.value > g.value ? 'host' : 'guest';
  result = { winner, loser: winner === 'host' ? 'guest' : 'host' };
  const p = dice[winner].body.position; halo.position.x = p.x; halo.position.z = p.z;
  chime(true); buzz([30, 40, 60]);
  burst({ x: p.x, y: 1.2, z: p.z }, ['#ffd166', PLAYERS[winner].color, '#ffffff'], 160, 6, 1.4, 1.6, 7, true);
  if (style === 'toon') fx.explode(p, [PLAYERS[winner].color, '#ffd166']);
  shake = 0.15; ui();
}
function newRound() {
  if (DUO) { duoPost({ op: DUO === 'host' ? 'open' : 'request' }); return; }
  result = null; tie = false;
  for (const d of Object.values(dice)) { d.status = 'ready'; d.value = null; d.label.classList.remove('show'); }
  ui();
}
function resetDice() {
  result = null; tie = false;
  for (const d of Object.values(dice)) {
    d.status = 'ready'; d.value = null; d.target = null; d.label.classList.remove('show');
    if (d.body.type !== CANNON.Body.DYNAMIC) { d.body.type = CANNON.Body.DYNAMIC; d.body.updateMassProperties(); }
  }
}

// ---------- Duo bridge ----------
// Native → page: window.valkyrDice.receive({action, ...}) with the dice events of opennow-duo.
// Page → native: ValkyrDiceBridge.post(json) (Android) or window.webkit / console fallback.
const duo = { round: 0, outcome: null, lastWinner: null };
function duoPost(msg) {
  const text = JSON.stringify(msg);
  try {
    if (window.ValkyrDiceBridge && window.ValkyrDiceBridge.post) window.ValkyrDiceBridge.post(text);
    else if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.valkyrDice) window.webkit.messageHandlers.valkyrDice.postMessage(text);
    else console.log('valkyr-dice', text);
  } catch (e) { /* bridge gone */ }
}
function duoShowOutcome() {
  const o = duo.outcome, h = dice.host, g = dice.guest;
  if (!o || h.status !== 'settled' || g.status !== 'settled') return;
  duo.outcome = null;
  if (o.action === 'tie') {
    tie = true; chime(false); buzz([20, 60, 20]); ui();
    setTimeout(() => { if (duo.round !== o.next) return; resetDice(); ui(); }, 1500);
    duo.round = o.next;
    return;
  }
  const winner = o.winner;
  duo.lastWinner = o;
  result = { winner, loser: winner === 'host' ? 'guest' : 'host' };
  const p = dice[winner].body.position; halo.position.x = p.x; halo.position.z = p.z;
  chime(winner === DUO); buzz([30, 40, 60]);
  burst({ x: p.x, y: 1.2, z: p.z }, ['#ffd166', PLAYERS[winner].color, '#ffffff'], 160, 6, 1.4, 1.6, 7, true);
  if (style === 'toon') fx.explode(p, [PLAYERS[winner].color, '#ffd166']);
  shake = 0.15; ui();
}
window.valkyrDice = {
  receive(ev) {
    if (typeof ev === 'string') { try { ev = JSON.parse(ev); } catch (e) { return; } }
    if (!DUO || !ev || typeof ev !== 'object') return;
    switch (ev.action) {
      case 'open':
        duo.round = ev.round | 0; duo.outcome = null; duo.lastWinner = null; resetDice(); ui();
        break;
      case 'throw': {
        if (ev.who !== OTHER || (ev.round | 0) !== duo.round) return;
        const value = ev.value | 0, power = ev.launch && ev.launch.power;
        if (value < 1 || value > 6) return;
        const go = () => release(OTHER, { value, power: Number(power) });
        if (dice[OTHER].status === 'ready') { press(OTHER, true); setTimeout(go, 280 + (Number(power) || 0.5) * 420); } else go();
        break;
      }
      case 'result':
      case 'tie':
        if ((ev.round | 0) !== duo.round) return;
        duo.outcome = ev; duoShowOutcome();
        break;
      case 'close':
        duo.round = 0; duo.outcome = null; ui();
        break;
      case 'look':
        if (ev.who !== OTHER) return;
        Object.assign(looks[OTHER], cleanLook(ev.look)); applyLook(OTHER);
        break;
    }
  },
};

// ---------- UI ----------
function ui() {
  for (const who of ['host', 'guest']) {
    const d = dice[who];
    const card = $(`card-${who}`), btn = $(`btn-${who}`);
    $(`score-${who}`).textContent = d.status === 'settled' ? d.value : d.status === 'rolling' ? '…' : '—';
    card.classList.toggle('won', !!result && result.winner === who);
    card.classList.toggle('lost', !!result && result.loser === who);
    btn.disabled = !(d.status === 'ready' || d.status === 'charging') || !!result || tie || (DUO && (who !== DUO || !duo.round));
    btn.classList.toggle('charging', d.status === 'charging');
    if (d.status !== 'charging') btn.style.setProperty('--p', '0%');
    btn.textContent = d.status === 'charging' ? (DUO && who !== DUO ? 'Agitando…' : '¡Suelta!') : d.status === 'ready' ? (DUO && who !== DUO ? `Esperando a ${PLAYERS[who].name}` : 'Mantén para agitar') : d.status === 'rolling' ? 'Rodando…' : 'Listo';
    $(`card-${who}`).querySelector('.name').textContent = PLAYERS[who].name + (DUO === who ? ' (tú)' : '');
  }
  const banner = $('banner'), sub = $('sub');
  if (TRY) {
    const d = dice.host, btn = $('btn-host');
    btn.disabled = d.status === 'rolling';
    btn.textContent = d.status === 'charging' ? '¡Suelta!' : d.status === 'rolling' ? 'Rodando…' : d.status === 'settled' ? 'Lanzar otra vez' : 'Mantén para agitar';
    banner.style.color = PLAYERS.host.color;
    banner.textContent = d.status === 'settled' ? `¡Sacaste ${d.value}!` : d.status === 'rolling' ? '' : 'Prueba tu dado';
    sub.textContent = d.status === 'settled' || d.status === 'rolling' ? '' : 'Mantén presionado para agitar y suelta para lanzar.';
    banner.classList.remove('pop'); void banner.offsetWidth; if (d.status === 'settled') banner.classList.add('pop');
    $('again').hidden = true;
    return;
  }
  const waiting = ['host', 'guest'].filter((w) => ['ready', 'charging'].includes(dice[w].status)).map((w) => PLAYERS[w].name);
  if (result) {
    const w = PLAYERS[result.winner];
    banner.textContent = `¡Te toca, ${w.name}!`; banner.style.color = w.color;
    const handsTurn = !DUO || (duo.lastWinner && duo.lastWinner.handsTurn);
    sub.textContent = `${dice[result.winner].value} contra ${dice[result.loser].value}` + (handsTurn ? ` · el mando pasa ${w.article}` : '');
    if (DUO) banner.textContent = result.winner === DUO ? '¡Te toca a ti!' : `¡Le toca a ${w.name}!`;
  } else if (tie) {
    banner.textContent = '¡Empate!'; banner.style.color = '#ffd166'; sub.textContent = 'Mismo número: lancen otra vez';
  } else {
    banner.textContent = waiting.length === 2 ? 'Cada uno lanza su dado' : waiting.length === 1 ? `Falta ${waiting[0]}…` : 'Rodando…';
    banner.style.color = ''; sub.textContent = 'Mantén presionado para agitar, suelta para lanzar. Gana el número más alto.';
  }
  banner.classList.remove('pop'); void banner.offsetWidth; if (result || tie) banner.classList.add('pop');
  $('again').hidden = !result;
  if (DUO) $('close').textContent = result ? 'A jugar' : 'Cerrar';
}
for (const who of ['host', 'guest']) {
  const btn = $(`btn-${who}`);
  btn.addEventListener('pointerdown', (e) => { e.preventDefault(); btn.setPointerCapture(e.pointerId); press(who); });
  btn.addEventListener('pointerup', () => release(who));
  btn.addEventListener('pointercancel', () => release(who));
  btn.addEventListener('keydown', (e) => { if ((e.key === ' ' || e.key === 'Enter') && !e.repeat) { e.preventDefault(); press(who); } });
  btn.addEventListener('keyup', (e) => { if (e.key === ' ' || e.key === 'Enter') release(who); });
  btn.addEventListener('contextmenu', (e) => e.preventDefault());
}
$('again').addEventListener('click', newRound);

function resize() {
  const wasPortrait = tray.portrait;
  if (!layoutTray()) return; // no real size yet: wait for the next resize
  renderer.setSize(host.clientWidth, host.clientHeight, false);
  if (wasPortrait !== tray.portrait || !resize.done) { for (const d of Object.values(dice)) if (d.status !== 'charging') placeAtSide(d); resize.done = true; }
}
new ResizeObserver(resize).observe(host);
if (location.hash === '#debug') window.__dice = dice;
if (DUO) {
  document.documentElement.dataset.duo = DUO;
  for (const who of ['host', 'guest']) $(`card-${who}`).querySelector('.avatar').textContent = PLAYERS[who].name.charAt(0).toUpperCase();
  $('close').hidden = false;
  $('close').addEventListener('click', () => duoPost({ op: 'close' }));
  document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && skinsPanel.hidden) duoPost({ op: 'close' }); });
}
try { resize(); } catch (e) { console.error(e); }
setStyle('toon'); applyLook('host'); applyLook('guest'); setBackdrop(!!DUO); ui(); step();
if (DUO) { duoPost({ op: 'ready' }); duoPost({ op: 'look', look: { ...looks[DUO] } }); }
if (TRY || SHOT) {
  document.documentElement.dataset[TRY ? 'try' : 'shot'] = '1';
  dice.guest.group.visible = false; world.removeBody(dice.guest.body);
  if (TRY) {
    $('close').hidden = false; $('close').textContent = 'Volver';
    $('close').addEventListener('click', () => duoPost({ op: 'close' }));
    document.addEventListener('keydown', (e) => { if (e.key === 'Escape') duoPost({ op: 'close' }); });
    ui();
  } else {
    scene.background = null; renderer.setClearColor(0x000000, 0);
    table.visible = false; trayLine.visible = false; halo.visible = false; dice.host.aura.visible = false;
    sun.shadow && (dice.host.mesh.castShadow = false);
  }
  duoPost({ op: 'ready' });
}
if (PICK) {
  document.documentElement.dataset.pick = '1';
  dice.guest.group.visible = false;
  pickerFor = 'host';
  toggleSkins(true);
  duoPost({ op: 'ready' });
}
