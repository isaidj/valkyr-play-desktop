// Cartoon look: cel shading + ink outlines + hand-painted 2D effects over the 3D scene.
import * as THREE from 'three';

const rand = (a, b) => a + Math.random() * (b - a);
const canvas = (w, h = w) => { const c = document.createElement('canvas'); c.width = w; c.height = h; return [c, c.getContext('2d')]; };
const tex = (c) => { const t = new THREE.CanvasTexture(c); t.colorSpace = THREE.SRGBColorSpace; return t; };

// ---------- Materials ----------
// Three hard light bands instead of a smooth gradient.
export function toonRamp() {
  const t = new THREE.DataTexture(new Uint8Array([70, 70, 70, 255, 165, 165, 165, 255, 255, 255, 255, 255]), 3, 1);
  t.minFilter = t.magFilter = THREE.NearestFilter; t.generateMipmaps = false; t.needsUpdate = true; return t;
}
// Toon material with a hard rim light, the Brawl Stars "edge glint".
export function toonMaterial(map, ramp, rim = '#ffffff', rimStrength = 0.55) {
  const m = new THREE.MeshToonMaterial({ map, gradientMap: ramp });
  m.userData.rim = { value: new THREE.Color(rim) };
  m.userData.rimStrength = { value: rimStrength };
  m.userData.flash = { value: 0 };
  m.userData.flashColor = { value: new THREE.Color('#ffffff') };
  m.onBeforeCompile = (shader) => {
    shader.uniforms.uRim = m.userData.rim; shader.uniforms.uRimStrength = m.userData.rimStrength;
    shader.uniforms.uFlash = m.userData.flash; shader.uniforms.uFlashColor = m.userData.flashColor;
    shader.fragmentShader = 'uniform vec3 uRim; uniform float uRimStrength; uniform float uFlash; uniform vec3 uFlashColor;\n' + shader.fragmentShader.replace(
      '#include <opaque_fragment>',
      `float rimF = 1.0 - max(dot(normal, normalize(vViewPosition)), 0.0);
       outgoingLight += uRim * step(0.6, rimF) * uRimStrength;
       outgoingLight = mix(outgoingLight, uFlashColor, clamp(uFlash, 0.0, 1.0) * 0.75);
       #include <opaque_fragment>`);
  };
  return m;
}
// Ink outline: a slightly larger back-face copy drawn in solid ink.
export function outlineFor(geometry, thickness = 1.08, color = '#0b0e17') {
  const o = new THREE.Mesh(geometry, new THREE.MeshBasicMaterial({ color, side: THREE.BackSide }));
  o.scale.setScalar(thickness); return o;
}

// Chunky flat pips with a little highlight, printed on cream.
const PIP_LAYOUT = { 1: [[0.5, 0.5]], 2: [[0.27, 0.27], [0.73, 0.73]], 3: [[0.27, 0.27], [0.5, 0.5], [0.73, 0.73]], 4: [[0.27, 0.27], [0.73, 0.27], [0.27, 0.73], [0.73, 0.73]], 5: [[0.27, 0.27], [0.73, 0.27], [0.5, 0.5], [0.27, 0.73], [0.73, 0.73]], 6: [[0.27, 0.25], [0.73, 0.25], [0.27, 0.5], [0.73, 0.5], [0.27, 0.75], [0.73, 0.75]] };
export function toonFace(value, pipColor) {
  const S = 256, [c, g] = canvas(S);
  g.fillStyle = '#fff8ec'; g.fillRect(0, 0, S, S);
  // a few dry brush strokes so the plastic reads as painted
  g.globalAlpha = 0.07; g.strokeStyle = '#c9a77a'; g.lineCap = 'round';
  for (let i = 0; i < 9; i++) { g.lineWidth = rand(8, 22); g.beginPath(); const y = rand(0, S); g.moveTo(-10, y); g.bezierCurveTo(S * 0.3, y + rand(-30, 30), S * 0.7, y + rand(-30, 30), S + 10, y + rand(-20, 20)); g.stroke(); }
  g.globalAlpha = 1;
  const r = value === 1 ? 34 : 25;
  for (const [x, y] of PIP_LAYOUT[value]) {
    const cx = x * S, cy = y * S;
    g.fillStyle = '#0b0e17'; g.beginPath(); g.arc(cx, cy, r + 5, 0, Math.PI * 2); g.fill();
    g.fillStyle = pipColor; g.beginPath(); g.arc(cx, cy, r, 0, Math.PI * 2); g.fill();
    g.fillStyle = 'rgba(255,255,255,.75)'; g.beginPath(); g.ellipse(cx - r * 0.35, cy - r * 0.38, r * 0.28, r * 0.18, -0.6, 0, Math.PI * 2); g.fill();
  }
  const t = tex(c); t.anisotropy = 8; return t;
}

// Painted table: big loose brush strokes in indigo tones.
export function paintedTable() {
  const S = 1024, [c, g] = canvas(S);
  const grad = g.createRadialGradient(S / 2, S / 2, 40, S / 2, S / 2, S * 0.62);
  grad.addColorStop(0, '#3b4f9a'); grad.addColorStop(0.55, '#26326a'); grad.addColorStop(1, '#141a3a');
  g.fillStyle = grad; g.fillRect(0, 0, S, S);
  g.lineCap = 'round';
  const tones = ['#4a62b8', '#2e3c80', '#1c2552', '#5671c9', '#3a2f74'];
  for (let i = 0; i < 260; i++) {
    g.strokeStyle = tones[i % tones.length]; g.globalAlpha = rand(0.05, 0.16); g.lineWidth = rand(18, 70);
    const x = rand(-100, S + 100), y = rand(-100, S + 100), a = rand(-0.5, 0.5) + (i % 2 ? 0 : Math.PI / 2), l = rand(120, 380);
    g.beginPath(); g.moveTo(x, y); g.quadraticCurveTo(x + Math.cos(a) * l * 0.5 + rand(-40, 40), y + Math.sin(a) * l * 0.5 + rand(-40, 40), x + Math.cos(a) * l, y + Math.sin(a) * l); g.stroke();
  }
  // dry-brush bristle streaks
  g.globalAlpha = 0.06; g.strokeStyle = '#ffffff'; g.lineWidth = 1.5;
  for (let i = 0; i < 900; i++) { const x = rand(0, S), y = rand(0, S), l = rand(20, 90); g.beginPath(); g.moveTo(x, y); g.lineTo(x + l, y + rand(-6, 6)); g.stroke(); }
  g.globalAlpha = 1;
  const t = tex(c); t.anisotropy = 8; return t;
}

// ---------- 2D painted effect textures ----------
function inkSplat(color, seed = Math.random()) {
  const S = 256, [c, g] = canvas(S), cx = S / 2, cy = S / 2;
  g.fillStyle = color;
  g.beginPath();
  const n = 26;
  for (let i = 0; i <= n; i++) {
    const a = (i / n) * Math.PI * 2, r = S * (0.26 + 0.1 * Math.sin(i * 3.1 + seed * 9) + rand(-0.03, 0.05));
    const x = cx + Math.cos(a) * r, y = cy + Math.sin(a) * r;
    i ? g.lineTo(x, y) : g.moveTo(x, y);
  }
  g.closePath(); g.fill();
  for (let i = 0; i < 14; i++) { // droplets and drips
    const a = rand(0, Math.PI * 2), d = S * rand(0.32, 0.46), r = rand(4, 14);
    g.beginPath(); g.arc(cx + Math.cos(a) * d, cy + Math.sin(a) * d, r, 0, Math.PI * 2); g.fill();
    g.lineWidth = r * 0.9; g.strokeStyle = color; g.lineCap = 'round'; g.beginPath(); g.moveTo(cx + Math.cos(a) * S * 0.25, cy + Math.sin(a) * S * 0.25); g.lineTo(cx + Math.cos(a) * (d - r), cy + Math.sin(a) * (d - r)); g.stroke();
  }
  // lighter inner wash, painted
  g.globalAlpha = 0.35; g.fillStyle = '#ffffff'; g.beginPath(); g.ellipse(cx - 14, cy - 18, S * 0.12, S * 0.08, -0.5, 0, Math.PI * 2); g.fill(); g.globalAlpha = 1;
  return tex(c);
}
function smackStar(fill, inner) {
  const S = 256, [c, g] = canvas(S), cx = S / 2, cy = S / 2;
  const pts = 11, path = (scale) => { g.beginPath(); for (let i = 0; i <= pts * 2; i++) { const a = (i / (pts * 2)) * Math.PI * 2, r = (i % 2 ? S * 0.2 : S * rand(0.36, 0.47)) * scale; const x = cx + Math.cos(a) * r, y = cy + Math.sin(a) * r; i ? g.lineTo(x, y) : g.moveTo(x, y); } g.closePath(); };
  path(1); g.fillStyle = '#0b0e17'; g.fill();
  path(0.86); g.fillStyle = fill; g.fill();
  path(0.5); g.fillStyle = inner; g.fill();
  return tex(c);
}
function brushStroke() { // dry brush: many parallel bristle lines with gaps, tapered ends
  const W = 512, H = 64, [c, g] = canvas(W, H);
  for (let i = 0; i < 44; i++) {
    const y = H * 0.1 + (i / 44) * H * 0.8, start = rand(0, W * 0.25), end = W - rand(0, W * 0.3);
    g.strokeStyle = `rgba(255,255,255,${rand(0.25, 0.9)})`; g.lineWidth = rand(1, 3);
    g.beginPath(); g.moveTo(start, y); g.bezierCurveTo(W * 0.35, y + rand(-3, 3), W * 0.65, y + rand(-3, 3), end, y + rand(-2, 2)); g.stroke();
  }
  return tex(c);
}
function noiseTex() {
  const S = 128, [c, g] = canvas(S), img = g.createImageData(S, S);
  // value noise, a few octaves, for the dissolve edge
  const grid = (n) => Array.from({ length: n * n }, () => Math.random());
  const oct = [[4, 0.5], [8, 0.3], [16, 0.2]].map(([n, w]) => [n, w, grid(n + 1)]);
  for (let y = 0; y < S; y++) for (let x = 0; x < S; x++) {
    let v = 0;
    for (const [n, w, gr] of oct) { const fx = (x / S) * n, fy = (y / S) * n, ix = Math.floor(fx), iy = Math.floor(fy), tx = fx - ix, ty = fy - iy; const at = (a, b) => gr[(b % (n + 1)) * (n + 1) + (a % (n + 1))]; const s = (t) => t * t * (3 - 2 * t); v += w * ((at(ix, iy) * (1 - s(tx)) + at(ix + 1, iy) * s(tx)) * (1 - s(ty)) + (at(ix, iy + 1) * (1 - s(tx)) + at(ix + 1, iy + 1) * s(tx)) * s(ty)); }
    const i = (y * S + x) * 4; img.data[i] = img.data[i + 1] = img.data[i + 2] = v * 255; img.data[i + 3] = 255;
  }
  g.putImageData(img, 0, 0);
  const t = new THREE.CanvasTexture(c); t.wrapS = t.wrapT = THREE.RepeatWrapping; return t;
}

// ---------- Effects system ----------
export function createToonFx(scene, camera) {
  const noise = noiseTex();
  const splats = {}; const stars = {}; const stroke = brushStroke();
  const splatFor = (color) => (splats[color] ||= [0, 1, 2].map((i) => inkSplat(color, i * 0.37)));
  const starFor = (fill) => (stars[fill] ||= smackStar(fill, '#ffffff'));
  const live = [];
  const STEP = 1 / 12; // effects animate "on twos", like hand-drawn FX

  // Dissolving painted quad. Its edge burns away through noise as it ages.
  function quad(map, { pos, size, life, grow = 1.6, flat = false, rot = rand(0, 6.28), edge = '#ffffff', spin = 0 }) {
    const mat = new THREE.ShaderMaterial({
      transparent: true, depthWrite: false,
      uniforms: { map: { value: map }, noise: { value: noise }, progress: { value: 0 }, edge: { value: new THREE.Color(edge) }, offset: { value: new THREE.Vector2(rand(0, 1), rand(0, 1)) } },
      vertexShader: 'varying vec2 vUv; void main(){ vUv = uv; gl_Position = projectionMatrix * modelViewMatrix * vec4(position,1.0); }',
      fragmentShader: `uniform sampler2D map; uniform sampler2D noise; uniform float progress; uniform vec3 edge; uniform vec2 offset; varying vec2 vUv;
        void main(){ vec4 c = texture2D(map, vUv); float n = texture2D(noise, vUv*1.3 + offset).r;
          float cut = progress * 1.15 - 0.08; if (c.a < 0.05 || n < cut) discard;
          float rim = 1.0 - smoothstep(cut, cut + 0.06, n);
          gl_FragColor = vec4(mix(c.rgb, edge, rim * step(0.02, progress)), c.a); }`,
    });
    const m = new THREE.Mesh(new THREE.PlaneGeometry(1, 1), mat);
    m.position.copy(pos);
    if (flat) m.rotation.x = -Math.PI / 2;
    m.renderOrder = 5; scene.add(m);
    live.push({ m, t: 0, life, size, grow, flat, rot, spin, nextStep: 0 });
  }
  // Tapered dry-brush trail behind a moving die.
  const trails = new Map();
  function trail(key, pos, color, width) {
    let tr = trails.get(key);
    if (!tr) {
      const N = 18, geo = new THREE.BufferGeometry(), positions = new Float32Array(N * 2 * 3), uvs = new Float32Array(N * 2 * 2), idx = [];
      for (let i = 0; i < N; i++) { uvs.set([i / (N - 1), 0, i / (N - 1), 1], i * 4); if (i < N - 1) { const a = i * 2; idx.push(a, a + 1, a + 2, a + 1, a + 3, a + 2); } }
      geo.setAttribute('position', new THREE.BufferAttribute(positions, 3)); geo.setAttribute('uv', new THREE.BufferAttribute(uvs, 2)); geo.setIndex(idx);
      const mat = new THREE.MeshBasicMaterial({ map: stroke, color, transparent: true, depthWrite: false, side: THREE.DoubleSide, opacity: 0.9 });
      const mesh = new THREE.Mesh(geo, mat); mesh.frustumCulled = false; mesh.renderOrder = 4; scene.add(mesh);
      tr = { mesh, pts: [], N, width }; trails.set(key, tr);
    }
    tr.width = width;
    if (pos) { tr.pts.unshift(pos.clone()); if (tr.pts.length > tr.N) tr.pts.pop(); }
    else if (tr.pts.length) tr.pts.pop();
    const p = tr.mesh.geometry.attributes.position, camDir = new THREE.Vector3();
    for (let i = 0; i < tr.N; i++) {
      const a = tr.pts[Math.min(i, tr.pts.length - 1)] || new THREE.Vector3(0, -5, 0), b = tr.pts[Math.min(i + 1, tr.pts.length - 1)] || a;
      const dir = new THREE.Vector3().subVectors(a, b); if (dir.lengthSq() < 1e-6) dir.set(1, 0, 0);
      camDir.subVectors(camera.position, a).normalize();
      const side = new THREE.Vector3().crossVectors(dir, camDir).normalize().multiplyScalar(tr.width * (1 - i / tr.N));
      p.setXYZ(i * 2, a.x + side.x, a.y + side.y, a.z + side.z); p.setXYZ(i * 2 + 1, a.x - side.x, a.y - side.y, a.z - side.z);
    }
    p.needsUpdate = true;
    tr.mesh.visible = tr.pts.length > 2;
  }

  return {
    impact(pos, color, s) {
      quad(starFor(s > 0.5 ? '#ffd166' : '#ffffff'), { pos: new THREE.Vector3(pos.x, pos.y + 0.15, pos.z), size: 0.7 + s * 1.3, life: 0.28 + s * 0.15, grow: 1.4, edge: color });
      if (s > 0.35) quad(splatFor(color)[Math.floor(rand(0, 3))], { pos: new THREE.Vector3(pos.x, 0.02, pos.z), size: 1.2 + s * 1.6, life: 0.7, grow: 1.25, flat: true, edge: '#ffffff' });
    },
    settle(pos, color) {
      quad(splatFor(color)[Math.floor(rand(0, 3))], { pos: new THREE.Vector3(pos.x, 0.02, pos.z), size: 2.2, life: 0.9, grow: 1.15, flat: true, edge: '#fff8ec' });
    },
    explode(pos, colors) {
      colors.forEach((c, i) => quad(splatFor(c)[i % 3], { pos: new THREE.Vector3(pos.x + rand(-0.4, 0.4), 0.03 + i * 0.002, pos.z + rand(-0.4, 0.4)), size: 2.1 + i * 0.7, life: 1.3 + i * 0.2, grow: 1.25, flat: true, edge: '#ffffff' }));
      for (let i = 0; i < 6; i++) {
        const a = (i / 6) * Math.PI * 2 + rand(-0.2, 0.2), d = rand(1.1, 1.8);
        quad(starFor(i % 2 ? '#ffd166' : colors[0]), { pos: new THREE.Vector3(pos.x + Math.cos(a) * d, rand(0.6, 1.6), pos.z + Math.sin(a) * d), size: rand(0.45, 0.8), life: rand(0.45, 0.8), grow: 1.4, edge: colors[0], spin: rand(-6, 6) });
      }
      quad(starFor('#ffffff'), { pos: new THREE.Vector3(pos.x, 1.4, pos.z), size: 1.7, life: 0.32, grow: 1.5, edge: '#ffd166' });
    },
    trail,
    update(dt, elapsed) {
      for (let i = live.length - 1; i >= 0; i--) {
        const f = live[i]; f.t += dt;
        const k = f.t / f.life;
        if (k >= 1) { scene.remove(f.m); f.m.geometry.dispose(); f.m.material.dispose(); live.splice(i, 1); continue; }
        // Step the drawing 12 times a second with a small wobble ("boil"), the hand-drawn trick.
        if (elapsed >= f.nextStep) {
          f.nextStep = elapsed + STEP;
          const pop = k < 0.15 ? 0.55 + (k / 0.15) * 0.55 : 1.1 - (k - 0.15) * 0.1 * f.grow;
          const sc = f.size * Math.max(0.2, pop * (1 + k * (f.grow - 1)));
          f.m.scale.set(sc * rand(0.96, 1.04), sc * rand(0.96, 1.04), 1);
          f.rot += f.spin * STEP;
          if (f.flat) f.m.rotation.z = f.rot + rand(-0.04, 0.04);
          else { f.m.quaternion.copy(camera.quaternion); f.m.rotateZ(f.rot + rand(-0.05, 0.05)); }
          f.m.material.uniforms.progress.value = Math.max(0, (k - 0.35) / 0.65);
        }
      }
    },
    clearTrails() { for (const tr of trails.values()) tr.mesh.visible = false; },
  };
}

// Screen-space speed lines drawn on a 2D canvas over the scene (manga style).
export function createSpeedLines(el) {
  const g = el.getContext('2d'); let bursts = [];
  return {
    burst(x, y, color) { bursts.push({ x, y, color, t: 0, seed: Math.random() * 1000 }); },
    draw(dt) {
      const w = el.clientWidth, h = el.clientHeight, dpr = Math.min(window.devicePixelRatio, 2);
      if (el.width !== Math.round(w * dpr)) { el.width = Math.round(w * dpr); el.height = Math.round(h * dpr); }
      g.setTransform(dpr, 0, 0, dpr, 0, 0); g.clearRect(0, 0, w, h);
      bursts = bursts.filter((b) => (b.t += dt) < 0.32);
      for (const b of bursts) {
        const k = b.t / 0.32, n = 26;
        g.strokeStyle = b.color; g.lineCap = 'round';
        for (let i = 0; i < n; i++) {
          const a = (i / n) * Math.PI * 2 + Math.sin(b.seed + i) * 0.1, r0 = 50 + k * 120 + (i % 3) * 18, len = (1 - k) * (60 + (i % 4) * 25);
          g.globalAlpha = (1 - k) * 0.85; g.lineWidth = 2 + (i % 3);
          g.beginPath(); g.moveTo(b.x + Math.cos(a) * r0, b.y + Math.sin(a) * r0); g.lineTo(b.x + Math.cos(a) * (r0 + len), b.y + Math.sin(a) * (r0 + len)); g.stroke();
        }
      }
      g.globalAlpha = 1;
    },
  };
}

// ---------- Dice skins ----------
// Each skin paints a face background, its pips, and how numerals look, so any skin works with pips or numbers.
const PIPS = { 1: [[0.5, 0.5]], 2: [[0.27, 0.27], [0.73, 0.73]], 3: [[0.27, 0.27], [0.5, 0.5], [0.73, 0.73]], 4: [[0.27, 0.27], [0.73, 0.27], [0.27, 0.73], [0.73, 0.73]], 5: [[0.27, 0.27], [0.73, 0.27], [0.5, 0.5], [0.27, 0.73], [0.73, 0.73]], 6: [[0.27, 0.25], [0.73, 0.25], [0.27, 0.5], [0.73, 0.5], [0.27, 0.75], [0.73, 0.75]] };
const mix = (a, b, t) => { const ca = new THREE.Color(a), cb = new THREE.Color(b); return '#' + ca.lerp(cb, t).getHexString(); };
const circle = (g, x, y, r) => { g.beginPath(); g.arc(x, y, r, 0, Math.PI * 2); g.fill(); };
function seeded(seed) { let s = Math.floor(seed * 1000) + 7; return () => ((s = (s * 9301 + 49297) % 233280) / 233280); }
function inkPip(g, x, y, r, fill, ring = '#0b0e17', shine = 'rgba(255,255,255,.75)') {
  g.fillStyle = ring; circle(g, x, y, r * 1.18); g.fillStyle = fill; circle(g, x, y, r);
  if (shine) { g.fillStyle = shine; g.beginPath(); g.ellipse(x - r * 0.35, y - r * 0.38, r * 0.28, r * 0.18, -0.6, 0, Math.PI * 2); g.fill(); }
}
function glowPip(g, x, y, r, c, core = '#ffffff') { g.shadowColor = c; g.shadowBlur = r * 1.1; g.fillStyle = c; circle(g, x, y, r); g.shadowBlur = 0; g.fillStyle = core; circle(g, x, y, r * 0.42); }
function engravedPip(g, x, y, r, light, dark, inner) { g.fillStyle = light; circle(g, x + r * 0.1, y + r * 0.14, r * 1.08); g.fillStyle = dark; circle(g, x, y, r); if (inner) { g.fillStyle = inner; circle(g, x, y, r * 0.42); } }
function noiseFill(g, S, rnd, color, n, rmax, alpha) { g.fillStyle = color; for (let i = 0; i < n; i++) { g.globalAlpha = rnd() * alpha; circle(g, rnd() * S, rnd() * S, rnd() * rmax); } g.globalAlpha = 1; }
function sigil(g, cx, cy, R, c, lw) { // occult seal: circle, triangle, ticks
  g.strokeStyle = c; g.lineWidth = lw; g.beginPath(); g.arc(cx, cy, R, 0, Math.PI * 2); g.stroke();
  g.beginPath(); for (let i = 0; i <= 3; i++) { const a = -Math.PI / 2 + (i / 3) * Math.PI * 2; g.lineTo(cx + Math.cos(a) * R * 0.92, cy + Math.sin(a) * R * 0.92); } g.stroke();
  for (let i = 0; i < 12; i++) { const a = (i / 12) * Math.PI * 2; g.beginPath(); g.moveTo(cx + Math.cos(a) * R, cy + Math.sin(a) * R); g.lineTo(cx + Math.cos(a) * R * 1.1, cy + Math.sin(a) * R * 1.1); g.stroke(); }
}
const RUNES = ['ᚠ', 'ᚢ', 'ᚦ', 'ᚨ', 'ᚱ', 'ᚲ', 'ᚷ', 'ᚹ', 'ᚺ', 'ᚾ', 'ᛁ', 'ᛃ', 'ᛇ', 'ᛈ', 'ᛉ', 'ᛊ', 'ᛏ', 'ᛒ', 'ᛖ', 'ᛗ', 'ᛚ', 'ᛜ', 'ᛞ', 'ᛟ'];

export const SKINS = {
  marfil: { name: 'Marfil', group: 'Clásicos', outline: '#0b0e17', rim: '#ffffff',
    bg(g, S) { const b = g.createLinearGradient(0, 0, S, S); b.addColorStop(0, '#fffaf1'); b.addColorStop(1, '#f1e9da'); g.fillStyle = b; g.fillRect(0, 0, S, S); },
    pip(g, x, y, r, c) { inkPip(g, x, y, r, c); }, num: (c) => ({ fill: c, stroke: '#0b0e17' }) },
  caramelo: { name: 'Caramelo', group: 'Clásicos', outline: '#0b0e17', rim: '#ffffff',
    bg(g, S, c) { const b = g.createLinearGradient(0, 0, S, S); b.addColorStop(0, mix(c, '#ffffff', 0.35)); b.addColorStop(0.55, c); b.addColorStop(1, mix(c, '#000000', 0.25)); g.fillStyle = b; g.fillRect(0, 0, S, S); g.fillStyle = 'rgba(255,255,255,.35)'; g.beginPath(); g.ellipse(S * 0.3, S * 0.18, S * 0.28, S * 0.07, -0.35, 0, Math.PI * 2); g.fill(); },
    pip(g, x, y, r) { inkPip(g, x, y, r, '#ffffff', '#0b0e17', null); }, num: () => ({ fill: '#ffffff', stroke: '#0b0e17' }) },
  pastel: { name: 'Pastel', group: 'Clásicos', outline: '#3a3050', rim: '#ffffff',
    bg(g, S, c) { g.fillStyle = mix(c, '#ffffff', 0.72); g.fillRect(0, 0, S, S); g.fillStyle = mix(c, '#ffffff', 0.55); g.beginPath(); g.ellipse(S * 0.78, S * 0.82, S * 0.4, S * 0.3, 0.4, 0, Math.PI * 2); g.fill(); },
    pip(g, x, y, r, c) { g.fillStyle = mix(c, '#000000', 0.15); circle(g, x, y, r); g.fillStyle = 'rgba(255,255,255,.6)'; circle(g, x - r * 0.3, y - r * 0.3, r * 0.25); }, num: (c) => ({ fill: mix(c, '#000000', 0.15), stroke: null }) },
  comic: { name: 'Cómic', group: 'Clásicos', outline: '#0b0e17', rim: '#ffffff',
    bg(g, S, c) { g.fillStyle = '#ffffff'; g.fillRect(0, 0, S, S); g.fillStyle = mix(c, '#ffffff', 0.35); const st = S / 18; for (let y = st / 2; y < S; y += st) for (let x = st / 2 + ((Math.round(y / st)) % 2) * st / 2; x < S; x += st) { const k = (x + y) / (2 * S); const r = Math.max(0, (k - 0.45) * st * 0.8); if (r > 0.4) circle(g, x, y, r); } g.strokeStyle = '#0b0e17'; g.lineWidth = S * 0.025; g.strokeRect(S * 0.04, S * 0.04, S * 0.92, S * 0.92); },
    pip(g, x, y, r, c) { g.fillStyle = '#0b0e17'; circle(g, x, y, r * 1.08); g.fillStyle = c; circle(g, x - r * 0.12, y - r * 0.12, r * 0.45); }, num: () => ({ fill: '#0b0e17', stroke: null }) },
  oro: { name: 'Oro', group: 'Metales', outline: '#3b2504', rim: '#fff3c4',
    bg(g, S) { const b = g.createLinearGradient(0, 0, S, S); b.addColorStop(0, '#ffe38a'); b.addColorStop(0.5, '#f5b82e'); b.addColorStop(1, '#b9770e'); g.fillStyle = b; g.fillRect(0, 0, S, S); g.strokeStyle = 'rgba(120,70,0,.45)'; g.lineWidth = S * 0.03; g.strokeRect(S * 0.05, S * 0.05, S * 0.9, S * 0.9); g.fillStyle = '#ffffff'; g.beginPath(); const sx = S * 0.82, sy = S * 0.16; for (let i = 0; i < 8; i++) { const a = (i / 8) * Math.PI * 2, rr = (i % 2 ? 0.016 : 0.062) * S; g.lineTo(sx + Math.cos(a) * rr, sy + Math.sin(a) * rr); } g.fill(); },
    pip(g, x, y, r, c) { engravedPip(g, x, y, r, '#fff1b8', '#5a3606', c); }, num: () => ({ fill: '#5a3606', stroke: '#fff1b8' }) },
  acero: { name: 'Acero', group: 'Metales', outline: '#0b0e17', rim: '#ffffff',
    bg(g, S, c, v, rnd) { const b = g.createLinearGradient(0, 0, 0, S); b.addColorStop(0, '#d9dee6'); b.addColorStop(0.5, '#9aa3b2'); b.addColorStop(1, '#6b7385'); g.fillStyle = b; g.fillRect(0, 0, S, S); for (let i = 0; i < S; i += 2) { g.strokeStyle = `rgba(255,255,255,${rnd() * 0.12})`; g.lineWidth = 1; g.beginPath(); g.moveTo(0, i); g.lineTo(S, i + rnd() * 2); g.stroke(); } for (const [x, y] of [[0.1, 0.1], [0.9, 0.1], [0.1, 0.9], [0.9, 0.9]]) { g.fillStyle = '#4a5160'; circle(g, x * S, y * S, S * 0.025); g.fillStyle = '#e6e9ef'; circle(g, x * S - 1, y * S - 1, S * 0.012); } },
    pip(g, x, y, r, c) { engravedPip(g, x, y, r, '#f1f3f7', '#20242e', c); }, num: () => ({ fill: '#20242e', stroke: '#f1f3f7' }) },
  obsidiana: { name: 'Obsidiana', group: 'Oscuros', outline: '#000000', rim: '#8a7dff',
    bg(g, S, c, v, rnd) { const b = g.createLinearGradient(0, 0, S, S); b.addColorStop(0, '#2a2438'); b.addColorStop(0.5, '#0c0a12'); b.addColorStop(1, '#1b1726'); g.fillStyle = b; g.fillRect(0, 0, S, S); g.strokeStyle = 'rgba(160,150,255,.18)'; g.lineWidth = S * 0.006; for (let i = 0; i < 5; i++) { g.beginPath(); let x = rnd() * S, y = rnd() * S; g.moveTo(x, y); for (let k = 0; k < 4; k++) { x += (rnd() - 0.5) * S * 0.4; y += (rnd() - 0.5) * S * 0.4; g.lineTo(x, y); } g.stroke(); } g.fillStyle = 'rgba(255,255,255,.12)'; g.beginPath(); g.moveTo(0, 0); g.lineTo(S * 0.5, 0); g.lineTo(0, S * 0.5); g.fill(); },
    pip(g, x, y, r, c) { glowPip(g, x, y, r * 0.9, mix(c, '#ff1744', 0.5), '#ffe1e6'); }, num: (c) => ({ fill: mix(c, '#ff1744', 0.5), stroke: null, glow: '#ff1744' }) },
  sombra: { name: 'Sombra', group: 'Oscuros', outline: '#000000', rim: '#6f5aa8',
    bg(g, S, c, v, rnd) { g.fillStyle = '#100c18'; g.fillRect(0, 0, S, S); for (let i = 0; i < 10; i++) { const x = rnd() * S, y = rnd() * S, r = S * (0.15 + rnd() * 0.3); const b = g.createRadialGradient(x, y, 0, x, y, r); b.addColorStop(0, `rgba(90,70,140,${0.2 + rnd() * 0.2})`); b.addColorStop(1, 'rgba(90,70,140,0)'); g.fillStyle = b; g.fillRect(0, 0, S, S); } },
    pip(g, x, y, r) { g.shadowColor = '#000'; g.shadowBlur = r; g.fillStyle = '#05030a'; circle(g, x, y, r * 1.05); g.shadowBlur = 0; g.fillStyle = 'rgba(200,180,255,.55)'; circle(g, x - r * 0.25, y - r * 0.25, r * 0.2); }, num: () => ({ fill: '#05030a', stroke: 'rgba(200,180,255,.55)' }) },
  oculto: { name: 'Oculto', group: 'Oscuros', outline: '#000000', rim: '#c9a227',
    bg(g, S) { g.fillStyle = '#1a0f12'; g.fillRect(0, 0, S, S); const b = g.createRadialGradient(S / 2, S / 2, S * 0.1, S / 2, S / 2, S * 0.75); b.addColorStop(0, 'rgba(120,20,30,.35)'); b.addColorStop(1, 'rgba(0,0,0,.4)'); g.fillStyle = b; g.fillRect(0, 0, S, S); sigil(g, S / 2, S / 2, S * 0.4, 'rgba(201,162,39,.45)', S * 0.008); },
    pip(g, x, y, r) { g.fillStyle = '#c9a227'; g.beginPath(); g.ellipse(x, y, r * 1.1, r * 0.62, 0, 0, Math.PI * 2); g.fill(); g.fillStyle = '#1a0f12'; circle(g, x, y, r * 0.42); g.fillStyle = '#ff2a3d'; circle(g, x, y, r * 0.18); }, num: () => ({ fill: '#c9a227', stroke: '#000000' }) },
  calavera: { name: 'Calavera', group: 'Oscuros', outline: '#000000', rim: '#ffffff',
    bg(g, S, c, v, rnd) { g.fillStyle = '#e8e0cc'; g.fillRect(0, 0, S, S); noiseFill(g, S, rnd, '#7a6a4f', 120, S * 0.02, 0.25); g.strokeStyle = 'rgba(60,45,30,.35)'; g.lineWidth = S * 0.006; for (let i = 0; i < 3; i++) { g.beginPath(); let x = rnd() * S, y = 0; g.moveTo(x, y); for (let k = 0; k < 5; k++) { x += (rnd() - 0.5) * S * 0.25; y += S * 0.2; g.lineTo(x, y); } g.stroke(); } },
    pip(g, x, y, r) { // tiny skull
      g.fillStyle = '#1b1410'; g.beginPath(); g.arc(x, y - r * 0.15, r, Math.PI, 0); g.lineTo(x + r * 0.75, y + r * 0.6); g.lineTo(x - r * 0.75, y + r * 0.6); g.closePath(); g.fill();
      g.fillStyle = '#e8e0cc'; circle(g, x - r * 0.38, y - r * 0.1, r * 0.26); circle(g, x + r * 0.38, y - r * 0.1, r * 0.26); g.beginPath(); g.moveTo(x, y + r * 0.1); g.lineTo(x - r * 0.12, y + r * 0.35); g.lineTo(x + r * 0.12, y + r * 0.35); g.fill(); },
    num: () => ({ fill: '#1b1410', stroke: null }) },
  runico: { name: 'Rúnico', group: 'Místicos', outline: '#0b0e17', rim: '#5ef2ff',
    bg(g, S, c, v, rnd) { const b = g.createLinearGradient(0, 0, S, S); b.addColorStop(0, '#3a3f4a'); b.addColorStop(1, '#22262e'); g.fillStyle = b; g.fillRect(0, 0, S, S); noiseFill(g, S, rnd, '#000', 140, S * 0.025, 0.25); g.font = `${Math.round(S * 0.085)}px serif`; g.textAlign = 'center'; g.textBaseline = 'middle'; g.fillStyle = 'rgba(94,242,255,.35)'; for (let i = 0; i < 10; i++) { const a = (i / 10) * Math.PI * 2; g.fillText(RUNES[Math.floor(rnd() * RUNES.length)], S / 2 + Math.cos(a) * S * 0.42, S / 2 + Math.sin(a) * S * 0.42); } },
    pip(g, x, y, r) { glowPip(g, x, y, r * 0.85, '#5ef2ff', '#e9fdff'); }, num: () => ({ fill: '#5ef2ff', stroke: null, glow: '#5ef2ff' }) },
  galaxia: { name: 'Galaxia', group: 'Místicos', outline: '#0b0e17', rim: '#b8a6ff',
    bg(g, S, c, v, rnd) { const b = g.createRadialGradient(S * 0.35, S * 0.35, 10, S / 2, S / 2, S * 0.8); b.addColorStop(0, '#3b2a7a'); b.addColorStop(0.6, '#1a1440'); b.addColorStop(1, '#0a0820'); g.fillStyle = b; g.fillRect(0, 0, S, S); g.globalAlpha = 0.35; g.fillStyle = c; for (let i = 0; i < 4; i++) { g.beginPath(); g.ellipse(rnd() * S, rnd() * S, S * (0.2 + rnd() * 0.2), S * (0.08 + rnd() * 0.08), rnd() * 3, 0, Math.PI * 2); g.fill(); } g.globalAlpha = 1; for (let i = 0; i < 70; i++) { g.fillStyle = `rgba(255,255,255,${0.4 + rnd() * 0.6})`; circle(g, rnd() * S, rnd() * S, rnd() * S * 0.007); } },
    pip(g, x, y, r, c) { glowPip(g, x, y, r * 0.85, '#ffffff', c); }, num: () => ({ fill: '#ffffff', stroke: null, glow: '#b8a6ff' }) },
  neon: { name: 'Neón', group: 'Místicos', outline: null, rim: null,
    bg(g, S, c) { g.fillStyle = '#0d1020'; g.fillRect(0, 0, S, S); g.strokeStyle = 'rgba(255,255,255,.06)'; g.lineWidth = 1; for (let i = S / 16; i < S; i += S / 8) { g.beginPath(); g.moveTo(i, 0); g.lineTo(i, S); g.moveTo(0, i); g.lineTo(S, i); g.stroke(); } g.shadowColor = c; g.shadowBlur = S * 0.07; g.strokeStyle = c; g.lineWidth = S * 0.02; g.strokeRect(S * 0.055, S * 0.055, S * 0.89, S * 0.89); g.shadowBlur = 0; },
    pip(g, x, y, r, c) { glowPip(g, x, y, r, c); }, num: (c) => ({ fill: c, stroke: null, glow: c }) },
  lava: { name: 'Lava', group: 'Elementos', outline: '#000000', rim: '#ffb35c',
    bg(g, S, c, v, rnd) { g.fillStyle = '#1b0d08'; g.fillRect(0, 0, S, S); g.lineCap = 'round'; for (let i = 0; i < 9; i++) { g.shadowColor = '#ff5a1f'; g.shadowBlur = S * 0.04; g.strokeStyle = i % 2 ? '#ff7a1f' : '#ffb347'; g.lineWidth = S * (0.008 + rnd() * 0.012); g.beginPath(); let x = rnd() * S, y = rnd() * S; g.moveTo(x, y); for (let k = 0; k < 3; k++) { x += (rnd() - 0.5) * S * 0.45; y += (rnd() - 0.5) * S * 0.45; g.lineTo(x, y); } g.stroke(); } g.shadowBlur = 0; },
    pip(g, x, y, r) { glowPip(g, x, y, r * 0.9, '#ff6a1f', '#fff1c1'); }, num: () => ({ fill: '#ffb347', stroke: '#000', glow: '#ff5a1f' }) },
  hielo: { name: 'Hielo', group: 'Elementos', outline: '#0b2a4a', rim: '#ffffff',
    bg(g, S, c, v, rnd) { const b = g.createLinearGradient(0, 0, S, S); b.addColorStop(0, '#e9fbff'); b.addColorStop(0.5, '#a8e6ff'); b.addColorStop(1, '#5fb8e8'); g.fillStyle = b; g.fillRect(0, 0, S, S); g.strokeStyle = 'rgba(255,255,255,.75)'; g.lineWidth = S * 0.005; for (let i = 0; i < 6; i++) { g.beginPath(); let x = rnd() * S, y = rnd() * S; g.moveTo(x, y); for (let k = 0; k < 3; k++) { x += (rnd() - 0.5) * S * 0.35; y += (rnd() - 0.5) * S * 0.35; g.lineTo(x, y); } g.stroke(); } g.fillStyle = 'rgba(255,255,255,.55)'; g.beginPath(); g.moveTo(S * 0.08, S * 0.08); g.lineTo(S * 0.45, S * 0.08); g.lineTo(S * 0.08, S * 0.45); g.fill(); },
    pip(g, x, y, r) { engravedPip(g, x, y, r, '#ffffff', '#1d5f8f', null); }, num: () => ({ fill: '#1d5f8f', stroke: '#ffffff' }) },
  gema: { name: 'Gema', group: 'Elementos', outline: '#0b0e17', rim: '#ffffff',
    bg(g, S, c, v, rnd) { const pts = []; for (let y = 0; y <= 4; y++) for (let x = 0; x <= 4; x++) pts.push([(x / 4) * S + (x % 4 ? (rnd() - 0.5) * S * 0.15 : 0), (y / 4) * S + (y % 4 ? (rnd() - 0.5) * S * 0.15 : 0)]); for (let y = 0; y < 4; y++) for (let x = 0; x < 4; x++) { const a = pts[y * 5 + x], b = pts[y * 5 + x + 1], d = pts[(y + 1) * 5 + x], e = pts[(y + 1) * 5 + x + 1]; for (const tri of [[a, b, e], [a, e, d]]) { g.fillStyle = mix(c, rnd() > 0.5 ? '#ffffff' : '#000000', rnd() * 0.45); g.beginPath(); g.moveTo(...tri[0]); g.lineTo(...tri[1]); g.lineTo(...tri[2]); g.closePath(); g.fill(); g.strokeStyle = 'rgba(255,255,255,.25)'; g.lineWidth = S * 0.006; g.stroke(); } } },
    pip(g, x, y, r) { inkPip(g, x, y, r, '#ffffff', '#0b0e17', null); }, num: () => ({ fill: '#ffffff', stroke: '#0b0e17' }) },

  mishu: { name: 'Mishu', group: 'Mascotas', outline: '#3b1f0b', rim: '#fff3e0', ears: true,
    bg(g, S, c, v, rnd) {
      const b = g.createLinearGradient(0, 0, 0, S); b.addColorStop(0, '#ffc98a'); b.addColorStop(1, '#f3a55a'); g.fillStyle = b; g.fillRect(0, 0, S, S);
      g.fillStyle = '#d97a2b'; // tabby stripes coming in from the edges
      for (let i = 0; i < 4; i++) { const y = S * (0.12 + i * 0.25) + (rnd() - 0.5) * S * 0.05; for (const side of [0, 1]) { g.beginPath(); const x0 = side ? S : 0, dir = side ? -1 : 1; g.moveTo(x0, y - S * 0.04); g.quadraticCurveTo(x0 + dir * S * 0.2, y, x0 + dir * S * 0.27, y + S * 0.01); g.quadraticCurveTo(x0 + dir * S * 0.18, y + S * 0.04, x0, y + S * 0.05); g.fill(); } }
      g.fillStyle = '#fff1df'; g.beginPath(); g.ellipse(S / 2, S * 0.95, S * 0.3, S * 0.16, 0, 0, Math.PI * 2); g.fill(); // cream chin patch
      if (v === 1) { // the cat's face; the nose is the single pip
        for (const ex of [0.32, 0.68]) { g.fillStyle = '#1b120c'; g.beginPath(); g.ellipse(ex * S, S * 0.4, S * 0.075, S * 0.095, 0, 0, Math.PI * 2); g.fill(); g.fillStyle = '#ffffff'; circle(g, ex * S - S * 0.022, S * 0.37, S * 0.028); circle(g, ex * S + S * 0.02, S * 0.43, S * 0.012); }
        g.fillStyle = 'rgba(255,120,150,.45)'; circle(g, S * 0.22, S * 0.6, S * 0.06); circle(g, S * 0.78, S * 0.6, S * 0.06);
        g.strokeStyle = '#1b120c'; g.lineWidth = S * 0.018; g.lineCap = 'round';
        g.beginPath(); g.moveTo(S * 0.42, S * 0.66); g.quadraticCurveTo(S * 0.46, S * 0.72, S * 0.5, S * 0.66); g.quadraticCurveTo(S * 0.54, S * 0.72, S * 0.58, S * 0.66); g.stroke();
        g.lineWidth = S * 0.01; for (const [x, dir] of [[0.3, -1], [0.7, 1]]) for (const dy of [-0.03, 0.02]) { g.beginPath(); g.moveTo(x * S, S * (0.6 + dy)); g.lineTo(x * S + dir * S * 0.22, S * (0.58 + dy * 2.2)); g.stroke(); }
      }
    },
    pip(g, x, y, r, c, v) {
      if (v === 1) { // heart nose
        const s = r * 0.55, ny = y + r * 0.05; g.fillStyle = '#ff7aa2'; g.beginPath(); g.moveTo(x, ny + s * 0.9); g.bezierCurveTo(x - s * 1.6, ny - s * 0.2, x - s * 0.6, ny - s * 1.3, x, ny - s * 0.4); g.bezierCurveTo(x + s * 0.6, ny - s * 1.3, x + s * 1.6, ny - s * 0.2, x, ny + s * 0.9); g.fill(); g.strokeStyle = '#1b120c'; g.lineWidth = r * 0.12; g.stroke(); return;
      }
      g.fillStyle = '#3b1f0b'; // paw print: main pad + four toe beans, pink inside
      g.beginPath(); g.ellipse(x, y + r * 0.25, r * 0.62, r * 0.5, 0, 0, Math.PI * 2); g.fill();
      for (const [dx, dy] of [[-0.62, -0.42], [-0.22, -0.78], [0.22, -0.78], [0.62, -0.42]]) circle(g, x + dx * r, y + dy * r, r * 0.26);
      g.fillStyle = '#ff9db8'; g.beginPath(); g.ellipse(x, y + r * 0.28, r * 0.42, r * 0.32, 0, 0, Math.PI * 2); g.fill();
      for (const [dx, dy] of [[-0.62, -0.42], [-0.22, -0.78], [0.22, -0.78], [0.62, -0.42]]) circle(g, x + dx * r, y + dy * r, r * 0.15);
    },
    num: () => ({ fill: '#3b1f0b', stroke: '#fff1df' }) },
};

export const SHAPES = { redondo: { name: 'Redondeado', radius: 0.16 }, afilado: { name: 'Afilado', radius: 0.05 }, gordito: { name: 'Gordito', radius: 0.3 } };

export function drawFace(g, S, skinId, value, color, faces = 'puntos') {
  const def = SKINS[skinId], rnd = seeded(value + skinId.length * 0.13);
  def.bg(g, S, color, value, rnd);
  if (faces === 'numeros') {
    const n = def.num(color);
    g.font = `900 ${Math.round(S * 0.6)}px Inter, system-ui, sans-serif`; g.textAlign = 'center'; g.textBaseline = 'middle';
    let y = S * 0.54;
    if (def.ears && value === 1) { g.font = `900 ${Math.round(S * 0.16)}px Inter, system-ui, sans-serif`; y = S * 0.9; } // keep the cat's face visible
    if (n.glow) { g.shadowColor = n.glow; g.shadowBlur = S * 0.08; }
    if (n.stroke) { g.lineWidth = S * 0.05; g.strokeStyle = n.stroke; g.lineJoin = 'round'; g.strokeText(String(value), S / 2, y); }
    g.fillStyle = n.fill; g.fillText(String(value), S / 2, y); g.shadowBlur = 0;
    if (value === 6) { g.fillStyle = n.fill; g.fillRect(S * 0.36, S * 0.86, S * 0.28, S * 0.035); } // underline so 6 never reads as 9
  } else {
    const r = (value === 1 ? 0.135 : 0.098) * S;
    for (const [x, y] of PIPS[value]) def.pip(g, x * S, y * S, r, color, value);
  }
}
export function skinTexture(skinId, value, color, faces, size = 256) {
  const [c, g] = canvas(size); drawFace(g, size, skinId, value, color, faces);
  const t = tex(c); t.anisotropy = 8; return t;
}
export function skinPreview(skinId, color, faces, size = 256) { const [c, g] = canvas(size); drawFace(g, size, skinId, 5, color, faces); return c; }

// 3D cat ears for skins that have them; they sit on the +y face (the "1" face, where the cat's face is painted).
export function makeEars(ramp) {
  const group = new THREE.Group();
  const fur = new THREE.MeshToonMaterial({ color: '#f3a55a', gradientMap: ramp });
  const pink = new THREE.MeshToonMaterial({ color: '#ff9db8', gradientMap: ramp });
  const ink = new THREE.MeshBasicMaterial({ color: '#3b1f0b', side: THREE.BackSide });
  const outer = new THREE.ConeGeometry(0.17, 0.3, 4, 1); const inner = new THREE.ConeGeometry(0.1, 0.2, 4, 1);
  for (const side of [-1, 1]) {
    const ear = new THREE.Group();
    const o = new THREE.Mesh(outer, fur); o.castShadow = true; o.rotation.y = Math.PI / 4; ear.add(o);
    const line = new THREE.Mesh(outer, ink); line.scale.setScalar(1.16); line.rotation.y = Math.PI / 4; ear.add(line);
    const i = new THREE.Mesh(inner, pink); i.position.set(0, -0.02, 0.06); i.rotation.y = Math.PI / 4; ear.add(i);
    ear.position.set(side * 0.27, 0.6, -0.28); ear.rotation.set(-0.25, 0, -side * 0.35);
    group.add(ear);
  }
  return group;
}
