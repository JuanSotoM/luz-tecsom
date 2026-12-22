# Detección de cámara y micrófono

La aplicación pregunta al sistema operativo si los dispositivos están en uso. No los abre ni lee audio o imagen. Al ESP32 solo llega `libre`, `en_junta` o `desconocido`.

Usa varios mecanismos a la vez, porque ninguno acierta en todas las computadoras. **Basta con que uno vea actividad** para estar en junta. Para estar Libre, alguno tiene que haber comprobado que el dispositivo está en reposo y ninguno contradecirlo. Si ninguno puede saberlo, el estado es Desconocido.

| | Mecanismo | Vigila | Cómo |
|---|---|---|---|
| **Windows** 10 1903+ | `registro`: marcas de *Configuración → Privacidad* (`ConsentStore`) | Cámara y micrófono | Eventos y una relectura por minuto |
| | `audio`: sesiones de grabación activas (WASAPI) | Micrófono | Consulta cada 2 s |
| | `sensores`: monitor de Media Foundation | Cámara | Eventos |
| **macOS** | `procesos`: programas con entrada de audio activa (macOS 14+) | Micrófono | Eventos y una relectura por minuto |
| | `aparatos`: dispositivos en marcha (CoreAudio, CoreMediaIO) | Cámara y micrófono | Igual |
| **Linux** | `fuentes`: micrófonos en marcha (PulseAudio o PipeWire) | Micrófono | Eventos |
| | `grabaciones`: programas que graban de un micrófono | Micrófono | Eventos |
| | `alsa`: solo si no hay servidor de sonido | Micrófono | Consulta cada 2 s |
| | `v4l2`: quién tiene abierto `/dev/video*` | Cámara | Eventos |

Ninguno necesita permisos de cámara ni micrófono.

## Historial para diagnosticar

`registro.log`, en la [carpeta de datos](instalacion.md#archivos-y-diagnóstico), anota cada cambio con lo que vio cada mecanismo y el nombre del programa, cuando el sistema lo da:

```
dispositivos: cámara: registro=no sensores=no · micrófono: registro=no audio=sí (chrome.exe)
disponibilidad propia estado=EnJunta
```

`sí` y `no` son lo que afirma ese mecanismo; `?`, que no pudo saberlo. Las horas están en UTC. El archivo **se queda en la computadora**: nada de esto se envía a la luz ni a ningún otro sitio.

Para verlo en vivo, sin necesitar la luz:

```bash
luzly --detectar
```

## Limitaciones generales

- **Micrófono silenciado dentro de la aplicación.** Teams, Zoom o Meet suelen mantener abierto el micrófono, así que sigue contando como junta. Algunas lo sueltan al silenciar; con la cámara también apagada, se verá Libre tras 8 s.
- **Estar en una junta solo escuchando**, sin cámara ni micrófono, no se puede detectar.
- **Cualquier uso cuenta**: dictado, notas de voz o grabar un video también son «en junta».

## macOS

- `aparatos` no cuenta los que también reproducen sonido, porque ahí no se distingue escuchar de hablar. En macOS 13 o anterior sí los cuenta, porque no hay otra forma: con audífonos USB que son a la vez entrada y salida, reproducir música puede contar como micrófono en uso.
- Programas que mantienen abierto el micrófono todo el tiempo (asistentes de voz, cancelación de ruido) dejarían a la persona siempre en junta. `--detectar` lo revela.
- La cámara del iPhone (Continuidad) aparece como una cámara más.

## Windows

- Las marcas del registro anteriores al último arranque se descartan: quedan así tras un apagado brusco. Si el reloj se corrige durante una junta, una marca válida puede parecer vieja; los otros dos mecanismos no dependen del reloj.
- Si un programa termina de forma anormal y Windows no anota el fin, la persona seguiría en junta hasta reiniciar o volver a usar ese programa.
- El registro es estable desde 2019, pero Microsoft no lo documenta como API. Los otros dos sí lo están.
- Las ediciones N sin el paquete multimedia no tienen `sensores`; quedan los otros.

## Linux

- Micrófono: se excluyen los monitores de salida (grabar lo que suena). Sin PulseAudio ni `pipewire-pulse` se consulta a ALSA, sin saber qué programa graba.
- Cámara: V4L2 no informa quién la usa. Solo se ven los procesos del mismo usuario cuyos descriptores sean legibles; si la abre un programa que los oculta (algunos procesos aislados), el estado es Desconocido, nunca Libre. Si ya la tenía abierta antes de iniciar la aplicación, no se detecta. Tener el dispositivo abierto cuenta como uso, aunque no esté capturando.
- Si no existe `/dev/video*`, la cámara se considera en reposo.
