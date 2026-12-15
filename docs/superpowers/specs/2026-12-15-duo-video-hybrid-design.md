# Valkyr Duo — video sin lag (híbrido) — diseño

**Intención.** La invitada (sobre todo desde un computador, a veces desde el celular) no debe sentir lag ni ver
imagen dañada. Hoy, con el anfitrión a 1440p/120 y la invitada en un celular por Wi-Fi: 500–700 ms de retraso
y macrobloques que nunca se recuperan (capturas del 15-dic).

**Enfoque elegido: C (híbrido), por fases.**
- **Fase A (este diseño):** reenvío intacto endurecido + aviso de perfil incompatible.
- **Fase B (diseño aparte, después):** conversión en el Mac (VideoToolbox → H.264 con ABR) como respaldo automático
  cuando el invitado no puede con el original o la red se degrada.

Enfoques descartados: B siempre (más latencia y trabajo para el caso PC, que es el principal), migrar a
Moonlight/Sunshine (investigado: GFN solo habla NVST; Sunshine en macOS es experimental, sin mandos virtuales ni
navegador).

## Causas confirmadas en el código (anfitrión)
1. Historial de reenvío de 128 paquetes (`valkyr_duo_rtc.rs`, `set_send_buffer_video(128)`): a ~50 Mbps son
   <30 ms; los NACK por Wi-Fi llegan tarde → pérdida permanente → corrupción.
2. El tap descarta frames de video (lock ocupado o cola llena, `duo_tap.rs::publish_if_active`) sin re-sincronizar.
3. Sin `playout-delay`: el receptor libwebrtc/navegador crece su jitter buffer libremente.
4. El input del invitado viaja por un DataChannel fiable y ordenado: una pérdida bloquea los botones detrás (HOL).
5. El stream completo de GFN (resolución/fps/códec/bitrate) se reenvía sin mirar si el invitado lo decodifica.

## Metas (fase A)
- **Recuperación de pérdidas:** caché RTX ~6000 paquetes / 1 s, buffer de envío acorde; RTX negociado.
- **Nunca imagen dañada:** si el anfitrión descarta o no puede recuperar un frame de video, deja de enviar video hasta
  el siguiente keyframe y pide IDR a GFN (con límite: ≥ 300 ms entre peticiones). El invitado de escritorio
  (`valkyr_duo_guest.rs`) descarta frames incompletos/dependientes hasta un keyframe en vez de decodificarlos.
- **Latencia mínima de reproducción:** cada frame de video lleva `playout-delay` min=0 / max=40 ms (libwebrtc Android y
  Chrome lo respetan; Safari puede ignorarlo).
- **Mando sin bloqueos:** canal `valkyr-input` no fiable y desordenado (`ordered:false, maxRetransmits:0`) con el
  estado completo del mando en cada mensaje + número de secuencia (el anfitrión ignora los viejos). Control
  (pedir mando, chat de estado, pings) sigue en el canal fiable `valkyr-duo`. Compatibilidad: si el invitado no abre
  `valkyr-input`, todo sigue por `valkyr-duo` como hoy.
- **Envío parejo:** activar BWE/pacer de str0m para no reventar el router con ráfagas de keyframes.
- **Capacidades del invitado:** al unirse, el invitado informa qué decodifica (códecs, resolución y fps máximos por
  hardware). Si el stream actual no cabe, el anfitrión muestra: *"El dispositivo de <nombre> no puede con
  <1440p/120 AV1>. Baja a <1080p60 H.264> en Configuración › corriente para jugar juntos sin lag."* (la conversión
  automática llega en fase B).
- **Diagnóstico visible:** el panel de Duo del anfitrión muestra pérdidas, reenvíos y keyframes pedidos; el invitado
  muestra códec/resolución/fps recibidos y retraso de reproducción.

## No-metas (fase A)
Recodificar; cambiar el perfil de GFN automáticamente; FEC propio; Windows como anfitrión con conversión.

## Anti-metas
Que el anfitrión pierda calidad o fps en su propia pantalla por culpa de Duo. Que se vea basura en vez de una pausa
breve. Que un invitado viejo (sin `valkyr-input`) deje de funcionar.

## Alcance por componente
| Componente | Repo | Cambios |
|---|---|---|
| Anfitrión (Rust) | valkyr-play-desktop | `valkyr_duo_rtc.rs` (RTX cache, buffer, playout-delay, BWE, canal `valkyr-input`), `duo_tap.rs` (marcar descarte → re-sync), `valkyr_duo.rs` (re-sync, límite de IDR, capacidades, aviso) |
| Invitado escritorio | valkyr-play-desktop | `valkyr_duo_guest.rs` (canal de input no fiable, descarte hasta keyframe, informar capacidades) |
| Invitado Android | valkyr-play-android | `ValkyrDuoRuntime.kt` (canal de input no fiable, capacidades vía `MediaCodecList`) |
| Invitado web | valkyr-duo-relay | `public/app.js` (canal no fiable, `RTCRtpReceiver.getCapabilities`, `jitterBufferTarget`/`playoutDelayHint` = 0) |

## Decisiones del constructor
Valores exactos de caché/tiempos dentro de los rangos dados; formato del mensaje de capacidades
(`{"type":"caps","video":[{"codec":"av1","maxW":…,"maxH":…,"maxFps":…,"hw":true}]}`); copy del aviso.
