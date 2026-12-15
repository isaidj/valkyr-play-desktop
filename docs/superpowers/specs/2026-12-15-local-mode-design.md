# Modo sin sesión (escritorio) — diseño corto

**Intención.** Poder abrir Valkyr Play sin iniciar sesión en GeForce NOW para configurar la app,
buscar actualizaciones o unirse a un Duo como invitado. Jugar sigue requiriendo sesión.

**Metas**
- Enlace discreto «Explorar sin iniciar sesión» en la pantalla de login.
- La app normal (barra lateral, Configuración, Actualizaciones, Acerca de) funciona sin sesión.
- Franja superior fija: «Modo sin sesión · puedes configurar y actualizar» + botón «Iniciar sesión».
- Inicio, Biblioteca, Tienda y Amigos siguen en la barra lateral, pero muestran una tarjeta
  «Inicia sesión para ver tus juegos» con acciones: Iniciar sesión, Unirse a Valkyr Duo, Configuración.
- En Configuración, la sección Cuenta se deja como está: ya contempla «sin sesión» (botón Iniciar sesión) y conserva el ajuste de Privacidad, útil justo en este modo. *(Ajuste del constructor durante la implementación.)*
- La elección se recuerda: el próximo arranque sin sesión abre directo en modo sin sesión.
- Iniciar sesión siempre a un clic; desde el login, en modo sin sesión, un enlace «Volver sin iniciar sesión».

**No-metas.** No se juega ni se carga catálogo sin sesión. Ser anfitrión de Duo sigue requiriendo sesión.
No se toca la versión consola/Android.

**Anti-metas.** Que la app se vea rota o vacía (páginas en blanco, spinners eternos, errores de red).
Que un juego intente lanzarse sin sesión (ya redirige al login; se mantiene).

**Reglas**
- `ShellStore.localMode` (persistido con `QtCore.Settings`, categoría `ValkyrPlay`) solo cuenta si no hay sesión.
- Al iniciar sesión con éxito se borra `localMode`, así cerrar sesión vuelve al login.
- `signInVisible` = sin restauración pendiente y (`route === "sign-in"` o (sin sesión y sin `localMode`)).

**Enfoques considerados**
1. *Elegido:* bandera en ShellStore + rutas de contenido sustituidas por un componente
   `DesktopSignInRequired` reutilizable. Un solo punto de verdad, mínimos cambios en páginas existentes.
2. Ocultar Inicio/Biblioteca/Tienda de la barra lateral: más simple, pero la app parece otra y
   rompe la memoria muscular; descartado.
3. Pantalla «modo limitado» separada con solo Ajustes: duplica UI; descartado.

**Decisiones del constructor:** copy exacto, icono de candado con assets existentes, estilos con
`DesktopTokens`/`DesktopButton`.
