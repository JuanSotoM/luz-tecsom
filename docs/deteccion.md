# Detección de cámara y micrófono

La aplicación pregunta al sistema operativo si los dispositivos están en uso. No los abre, no lee audio ni imagen, y no registra ni envía qué programa los usa. Al ESP32 solo llega `libre`, `en_junta` o `desconocido`.

Para comprobarla en cualquier equipo, sin necesitar la luz:

```bash
luzly --detectar
```

Imprime un cambio por línea mientras abres y cierras la cámara o el micrófono.

| | Cámara | Micrófono | Mecanismo | Permisos |
|---|---|---|---|---|
| **macOS** | CoreMediaIO, `DeviceIsRunningSomewhere` | macOS 14+: procesos con entrada activa (`ProcessIsRunningInput`). Antes: dispositivo en marcha | Eventos, más una relectura por minuto | Ninguno de cámara ni micrófono |
| **Windows** 10 1903+ | Registro `ConsentStore\webcam` | Registro `ConsentStore\microphone` | Eventos del registro, más una relectura por minuto | Ninguno |
| **Linux** | `inotify` sobre `/dev/video*` y `/proc/*/fd` | PulseAudio o PipeWire (`pipewire-pulse`) | Eventos | Ninguno |

## Limitaciones generales

- **Micrófono silenciado dentro de la aplicación.** Teams, Zoom o Meet suelen mantener abierto el micrófono, así que sigue contando como junta. Algunas lo sueltan al silenciar; con la cámara también apagada, se verá Libre tras 8 s.
- **Estar en una junta solo escuchando**, sin cámara ni micrófono, no se puede detectar.
- **Cualquier uso cuenta**: dictado, notas de voz o grabar un video también son «en junta».

## macOS

- En macOS 13 o anterior solo se puede preguntar por dispositivo. Con audífonos USB que son a la vez entrada y salida, reproducir música puede contar como micrófono en uso.
- Programas que mantienen abierto el micrófono todo el tiempo (asistentes de voz, cancelación de ruido) dejarían a la persona siempre en junta. `--detectar` lo revela.
- La cámara del iPhone (Continuidad) aparece como una cámara más.

## Windows

- Es la misma información que muestra *Configuración → Privacidad*. Las marcas anteriores al último arranque se descartan: quedan así tras un apagado brusco.
- Si un programa termina de forma anormal y Windows no anota el fin, la persona seguiría en junta hasta reiniciar o volver a usar ese programa.
- El mecanismo es estable desde 2019, pero Microsoft no lo documenta como API. Si desapareciera, el estado sería Desconocido.

## Linux

- Micrófono: se excluyen los monitores de salida (grabar lo que suena). Sin PulseAudio ni `pipewire-pulse`, el estado es Desconocido.
- Cámara: V4L2 no informa quién la usa. Solo se ven los procesos del mismo usuario cuyos descriptores sean legibles; si la abre un programa que los oculta (algunos procesos aislados), el estado es Desconocido, nunca Libre. Si ya la tenía abierta antes de iniciar la aplicación, no se detecta. Tener el dispositivo abierto cuenta como uso, aunque no esté capturando.
- Si no existe `/dev/video*`, la cámara se considera en reposo.
