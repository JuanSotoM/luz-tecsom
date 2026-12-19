# Reglas de estado y color

Las aplica solo el ESP32 ([`nucleo/src/servidor.rs`](../nucleo/src/servidor.rs), [`firmware/src/luz.rs`](../firmware/src/luz.rs)). Cada fila tiene su prueba en [`nucleo/tests/servidor.rs`](../nucleo/tests/servidor.rs) o [`firmware/host-tests/tests/luz.rs`](../firmware/host-tests/tests/luz.rs).

Se evalúan en orden, contando solo a los usuarios conectados:

| Situación | Estado general | Luz | Icono |
|---|---|---|---|
| Dos o más en junta | `multiple` | Color global de junta múltiple, fijo | Arco lleno, del mismo color |
| Exactamente una en junta | `individual` | Color de esa persona, fijo | Arco lleno, del mismo color |
| Nadie en junta y alguien `desconocido` | `desconocido` | Ámbar que pulsa despacio | Arco ámbar con un punto |
| Todos libres | `libre` | Color global libre, fijo | Arco lleno, del mismo color |
| Nadie conectado | `sin_usuarios` | **Apagada** | (no hay quien lo vea) |

## Casos que la especificación dejaba abiertos

- **Junta y desconocido a la vez.** Una junta confirmada sí es información: se muestra. El desconocido podría estar también en junta, así que con una junta confirmada la luz podría quedarse corta, pero nunca dice «libre» sin saberlo.
- **Nadie conectado.** Apagada: no afirma nada, y evita que la luz quede encendida de noche. No se distingue de un equipo sin corriente; `GET /api/v1/info` lo aclara.
- **Alguien pierde la conexión en junta.** Sigue en junta hasta 30 s después de su último mensaje; después, desconectado. Si sale con *Salir*, el cambio es inmediato.
- **El ESP32 acaba de arrancar.** Es el caso «nadie conectado»: apagada hasta que se conecta la primera aplicación. No se restaura el color anterior.
- **Modo manual.** El estado general se sigue calculando y publicando; solo cambia lo que enseñan las tiras.

## Qué color se ve realmente

Las tiras limitan cada canal a 0xD5, y los grises (r = g = b) a 0xA7, como la aplicación original del fabricante. Un color muy oscuro se verá apagado: conviene elegir colores vivos. Un color personal parecido al global resta información; el sistema no lo impide.

## De los dispositivos a la disponibilidad

| Cámara | Micrófono | Disponibilidad |
|---|---|---|
| en uso | cualquiera | En junta |
| cualquiera | en uso | En junta |
| en reposo | en reposo | Libre |
| cualquier otra combinación con «no se puede saber» | | Desconocido |

Para cambiar a «en junta» hay que mantenerlo **3 s** (descarta vistas previas y pruebas de sonido). Para dejar de estarlo, **8 s** (tolera cambiar de audífonos o de cámara). Al arrancar se adopta el estado real sin esperar.
