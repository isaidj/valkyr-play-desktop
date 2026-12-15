# Modo sin sesión — plan de implementación

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Abrir la app de escritorio sin sesión para configurar, actualizar o unirse a un Duo como invitado.

**Architecture:** Bandera persistida `ShellStore.localMode`; `DesktopApp` deja de forzar el login cuando está activa y
sustituye las rutas que necesitan cuenta por un componente reutilizable `DesktopSignInRequired`; `DesktopShell` pinta una franja.

**Tech Stack:** Qt 6.8 QML (QtQuick, QtCore.Settings), tests QML de smoke existentes no disponibles en este contenedor → verificación con `qmllint`.

**Spec:** `docs/superpowers/specs/2026-12-15-local-mode-design.md`

## Global Constraints
- Copy en español, como el resto de textos de Valkyr Duo.
- `localMode` solo cuenta si `!ShellStore.signedIn`; se borra al iniciar sesión.
- Estilos solo con `DesktopTokens`, `DesktopButton`, `BodyText`, `MonoText` existentes.

## Review Focus
- Arranque con sesión guardada caducada + `localMode` activo → abre en modo sin sesión, sin parpadeo del login (respetar `authRestorePending`).
- Pulsar «Jugar» por otra vía (atajo, paleta de comandos, enlace directo) → lleva al login; desde ahí «Volver sin iniciar sesión» regresa.
- Cerrar sesión estando con sesión → vuelve al login (la bandera ya se borró al iniciar sesión).
- Cancelar el login (QR/navegador) estando en modo sin sesión → no queda atrapado: el enlace de volver sigue visible.
- Selector de cuentas / «Añadir cuenta» desde la barra lateral sin sesión → va a Configuración › Cuenta con la tarjeta, no rompe.

---

### Task 1: Estado `localMode` en ShellStore
**Files:** Modify `opennow-qt/qml/state/ShellStore.qml`
**Produces:** `property bool localMode`, `readonly property bool localModeActive` (= `localMode && !signedIn`),
`function enterLocalMode()`, `function requestSignIn()` (navega a `sign-in`).
- [ ] Persistir con `QtCore.Settings { category: "ValkyrPlay"; property alias localMode: root.localMode }`.
- [ ] `onSignedInChanged: if (signedIn) localMode = false`.
- [ ] `qmllint` sin errores nuevos.

### Task 2: Gating de login y tarjeta reutilizable
**Files:** Create `opennow-qt/qml/desktop/auth/DesktopSignInRequired.qml`; Modify `DesktopApp.qml`, `DesktopSignInScreen.qml`, registro QML (CMake/qmldir del módulo).
**Consumes:** Task 1.
- [ ] `signInVisible` = `!profileRouteVisible && !authRestorePending && (route === "sign-in" || (!signedIn && !localMode))`.
- [ ] `DesktopSignInRequired { title; body; showDuo }` con acciones: «Iniciar sesión», «Unirse a Valkyr Duo», «Abrir Configuración».
- [ ] `contentForRoute`: home/library/store/friends → tarjeta con copy por ruta cuando `localModeActive`.
- [ ] Login: enlace «Explorar sin iniciar sesión» (o «Volver sin iniciar sesión» si ya está en modo local) → `enterLocalMode()` + navegar a `home`.
- [ ] `qmllint` sin errores nuevos.

### Task 3: Franja de modo sin sesión y secciones de Cuenta
**Files:** Modify `DesktopShell.qml`, `DesktopSettingsScreen.qml`.
- [ ] Franja de 36 px bajo la cabecera cuando `localModeActive`, con texto y botón «Iniciar sesión»; `contentHost` se desplaza.
- [x] Configuración › Cuenta: sin cambios (ya maneja «sin sesión» y conserva Privacidad).
- [ ] `qmllint` sin errores nuevos; commit y push (dispara build).
