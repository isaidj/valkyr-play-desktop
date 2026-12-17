# Valkyr Duo — prototipo de dados 3D

Prototipo web del modo dados (física con cannon-es, render con three.js, estilo cartoon con efectos 2D pintados).
Publicado en: https://claude.ai/artifact/VT9ut8xdFymWZFDverj2pN

Compilar:
```
npm i three@0.170.0 cannon-es@0.20.0 esbuild@0.24.0
npx esbuild src/dice.js --bundle --minify --format=iife --target=es2020 --outfile=dice.js
```
Abrir `index.html`. `#debug` expone `window.__dice` para pruebas.

Contenido: `src/dice.js` (escena, física, interacción, UI), `src/toon.js` (cel shading, contornos, efectos 2D,
17 estilos de dado, formas, caras con puntos o números, orejas de Mishu).

Modos por URL: `?duo=host|guest` (partida Duo), `?pick=1` (selector antiguo), `?try=1&look=…` ("Probar en 3D" desde
la pantalla nativa "Mi dado" de Android: un solo dado, botón de lanzar y "Volver"), `?shot=1&look=…` (solo el dado
sobre fondo transparente). Miniaturas de Android: `node tools/thumbs.js index.html <assets/duo-dice/thumbs>`.
