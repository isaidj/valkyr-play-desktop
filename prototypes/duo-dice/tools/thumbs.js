// Renders the die thumbnails of the Android "Mi dado" picker (assets/duo-dice/thumbs) with ?shot=1.
// node tools/thumbs.js <index.html of the built page> <out dir>   (needs playwright)
const { chromium } = require('playwright');
const path = require('path');
const page = 'file://' + path.resolve(process.argv[2] || 'index.html'), out = path.resolve(process.argv[3] || 'thumbs');
const skins = ['marfil', 'caramelo', 'pastel', 'comic', 'oro', 'acero', 'obsidiana', 'sombra', 'oculto', 'calavera', 'runico', 'galaxia', 'neon', 'lava', 'hielo', 'gema', 'mishu'];
(async () => {
  require('fs').mkdirSync(out, { recursive: true });
  const b = await chromium.launch();
  const p = await b.newPage({ viewport: { width: 160, height: 160 }, deviceScaleFactor: 1 });
  for (const sk of skins) for (const sh of ['redondo', 'afilado', 'gordito']) for (const f of ['puntos', 'numeros']) {
    await p.goto(`${page}?shot=1&look=${sk}.${sh}.${f}`); await p.waitForTimeout(700);
    await p.screenshot({ path: `${out}/dice_${sk}_${sh}_${f}.png`, omitBackground: true });
  }
  await b.close();
})();
