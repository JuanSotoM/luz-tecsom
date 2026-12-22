# Registro de pruebas

Fecha: 19 y 22 de diciembre de 2026. Aplicación 0.1.0 y 0.2.0, firmware 0.4.0. Equipo: MacBook Pro con Apple Silicon, macOS 26.6.2. Windows: 11 Pro x64 (10.0.26200). Linux: Ubuntu 24.04 x86-64 con GNOME 46 en X11, y contenedor Debian 12 (ARM64).

El firmware ya corre en la luz de la oficina, con 7 equipos conectados; falta el guion completo de la placa.

## Estado por plataforma

| | macOS (Apple Silicon) | macOS (Intel) | Linux | Windows | ESP32 |
|---|---|---|---|---|---|
| Compila | Sí | Sí | Sí (x86-64 y ARM64) | Sí | Sí |
| Pruebas automáticas | 31 de 31 | — | 32 de 32, más la de micrófono | 29 de 29 | 32 de 32 en host |
| Ejecución real | Contra el simulador | `--version` con Rosetta | Ubuntu con GNOME: completa, contra el simulador | Completa, contra el simulador; detección con una marca simulada | **Pendiente** |
| Paquete | `.dmg` universal, firma ad hoc | Incluido | `.tar.gz`: instala y desinstala | Instalador `.exe`: instala, actualiza y desinstala | Imagen OTA |

El flujo *CI* pasa completo en GitHub Actions (macOS, Windows, Linux y firmware). El flujo *Publicar* **todavía no se ha ejecutado**.

## Pruebas automáticas

| Conjunto | Cantidad | Qué cubre |
|---|---|---|
| `nucleo` | 24 | Reglas de color, sesiones, persistencia, suplantación, límites, clave, modo manual |
| `firmware/host-tests` | 32 | Efectos y codificación (29 ya existentes) y la traducción del estado a la luz (3) |
| `desktop`, unitarias | 23 en macOS, 24 en Linux | Antirrebote, eventos, menú, iconos, formulario, ajustes, mDNS |
| `desktop/tests/conectividad.rs` | 8 | Clientes reales por TCP contra la lógica real del servidor |
| Micrófono en Linux | 1 | PulseAudio real con dispositivos virtuales: detecta la grabación y no confunde los monitores de salida |

## Escenarios de la especificación (§23)

«Lógica real» significa que corre el mismo código que el firmware, en la computadora.

| Escenario | Resultado | Dónde |
|---|---|---|
| Estados y colores: los 11 escenarios | Probado con lógica real | `nucleo/tests/servidor.rs`, `conectividad.rs` |
| Cliente nuevo, reconexión, caída en junta, expiración | Probado con lógica real | `conectividad.rs` |
| Reinicio del servidor, con recuperación de la configuración | Probado con lógica real; NVS real pendiente | `conectividad.rs` |
| Eventos perdidos y duplicados, red congelada | Probado con lógica real | `conectividad.rs` |
| 10 clientes con cambios simultáneos | Probado con lógica real | `conectividad.rs` |
| Suplantación, solicitudes inválidas, versión incompatible | Probado con lógica real | ambos |
| Descubrimiento por mDNS | Probado con el respondedor de macOS; el del ESP32, pendiente | manual |
| Cambio de IP del ESP32 | Implementado, **pendiente** | — |
| Apagar o suspender la computadora | Caída sin despedida: probada. Suspensión real: **pendiente** | `conectividad.rs` |
| Activaciones breves, cambio de dispositivo, sin permisos | Probado en la lógica | `deteccion.rs` |
| Cámara y micrófono reales | macOS: lectura y suscripción verificadas; **transición real pendiente**. Linux: micrófono físico probado, cámara solo con un archivo que la imita | manual |
| Micrófono silenciado, Teams, Zoom, Meet y otras | **Pendiente** | — |
| Clientes de varios sistemas a la vez | **Pendiente** | — |
| Memoria, estabilidad y funcionamiento prolongado del ESP32 | **Pendiente** | — |

## Comprobaciones manuales en macOS

- Reproducir audio (en silencio) genera eventos del sistema y **no** se confunde con una junta.
- La aplicación tiene un solo socket, saliente. No escucha en ningún puerto.
- Una segunda instancia termina sin hacer nada.
- Cuando el sistema la cierra, se despide: el servidor la marca desconectada al instante.
- La página del dispositivo, servida por el simulador: definir la clave, ver usuarios, activar y desactivar el modo manual. Un nombre con HTML se muestra como texto.
- La ventana se revisó en imágenes generadas con `examples/capturas.rs`. **El icono en la barra y el menú no se han revisado a la vista**, ni se ha recorrido el formulario con el ratón.

## Comprobaciones manuales en Ubuntu 24.04 (GNOME 46, X11)

- Compila desde cero en 2 min 7 s. El `.tar.gz` instala, aparece en el menú de aplicaciones, desinstala y vuelve a instalar.
- Al abrirla por primera vez muestra el registro; GNOME recibe el icono por la extensión AppIndicator que trae Ubuntu.
- Menú, accionado por D-Bus: lectura completa, *Configuración*, *Salir* y activar y desactivar *Iniciar automáticamente* (crea y borra el archivo de `autostart`). No se reinició la sesión para ver el inicio real.
- Micrófono físico: el sistema lo nota en 0.2 s, se confirma a los 3 s, el servidor pasa a `individual` con el color de la persona, y vuelve a libre 8 s después de soltarlo. Grabar el monitor de la salida no cuenta.
- Icono entregado a GNOME: blanco (libre), azul (en junta) y el de sin conexión. No se vio en pantalla: esa capa no se puede capturar con NVIDIA.
- Sin puertos a la escucha. 67 MB residentes.
- Sin probar: Wayland, cámara (el equipo no tiene) y otros escritorios.

## Comprobaciones manuales en Windows 11

- Compila desde cero en 2 min 34 s. `clippy` y las pruebas pasan.
- Instalador, sin permisos de administrador: instala, crea el acceso en Inicio, actualiza con la aplicación abierta y desinstala quitando programa, acceso e inicio automático. Conserva la configuración.
- Se revisaron a la vista la ventana, el menú y el icono del programa. Windows 11 esconde el icono de la barra tras la flecha, así que no se vio ahí.
- Menú: *Salir* y activar y desactivar *Iniciar automáticamente* (clave `Run`). Una segunda instancia no se duplica.
- Detección (0.1.0): ese equipo no tiene cámara ni micrófono. Se escribió en `ConsentStore` una marca como la de un programa en uso: la aplicación la notó al instante, pasó a «En junta» a los 3 s y volvió a Libre 8 s después de cerrarla.
- `--version` escribe en una consola y al redirigir. Sin puertos a la escucha. 18 MB de conjunto de trabajo y 0.08 s de CPU en 28 s.

## Detección 0.2.0 con cámara y micrófono reales (Windows 11, MacBook Pro)

Las dos versiones corriendo a la vez, con el micrófono abierto en los tres casos:

| Caso | 0.1.0 | 0.2.0 |
|---|---|---|
| Uso normal | En junta | En junta |
| El reloj se corrige y la marca del registro parece anterior al arranque | **Vuelve a Libre con el micrófono abierto** | En junta (`audio`) |
| Un programa tiene la marca ilegible | **Desconocido** | En junta |

- Los dos fallos se provocaron a propósito, cambiando marcas del registro; no se han confirmado en las computadoras donde falló la oficina.
- Cámara: la app Cámara y Edge se ven por `registro` y por `sensores`. Micrófono: Edge y una grabación clásica, por `registro` y por `audio`.
- 0.1.0 detectó 19 de 19 activaciones normales en este equipo: la falla no es general.
- 0.13 s de CPU en 35 s, en un Core i5 de 2013, y 20 MB. Es la consulta de audio cada 2 s.
- Linux: los dos mecanismos de micrófono, con PulseAudio en un contenedor. Falta repetirlo en Ubuntu con el micrófono físico.
- macOS: reproducir audio sigue sin contar como junta. La activación real con la 0.2.0 está pendiente.

En la luz real: 22 de 22 consultas respondidas por su IP desde dos equipos, 126 KB de memoria libre y 99 KB de mínimo con 7 clientes.

## Mediciones

Compilación de publicación, macOS, conectada al simulador, con la ventana cerrada y sin cambios de estado.

| Medida | Valor | Cómo |
|---|---|---|
| CPU | 0.13 s en 12 min, incluido el arranque (≈ 0.02 %) | `ps -o time,etime` |
| Memoria | 12 MB de huella (62 MB residentes, con bibliotecas compartidas del sistema) | `footprint`, `ps -o rss` |
| Red | 2.6 KB recibidos y 3.0 KB enviados en 12 min | `nettop`, sin cabeceras TCP/IP |
| Arranque hasta conectar | 0.05 a 0.27 s | `registro.log` |
| Ejecutable | 5.3 MB (ARM64), 11.2 MB (universal) | `ls -l` |
| Instantánea máxima (16 usuarios) | 2,575 bytes | Prueba de `nucleo` |
| Imagen del firmware | 1,499,824 bytes (76 % de la partición); la 0.3.0, 1,386,304 | `espflash save-image` |

Sin medir: consumo con la ventana abierta, energía, y todo lo del ESP32.

## Guion para lo pendiente

### 1. Detección (cada sistema, 5 min, sin la luz)

Ejecuta `luzly --detectar` y anota qué imprime al:

1. Abrir y cerrar la cámara (Photo Booth, Cámara, Cheese).
2. Grabar una nota de voz.
3. Entrar a una llamada de Teams, Zoom y Meet; silenciar el micrófono; apagar la cámara; salir.
4. Cambiar a audífonos Bluetooth durante la llamada.
5. Reproducir música sin estar en llamada: debe seguir en reposo.

### 2. Placa

Antes de actualizar la luz de la oficina, conviene probar en la placa de desarrollo.

1. Cargar el firmware ([firmware.md](firmware.md)). La luz queda apagada; `curl http://luz.local/api/v1/info` responde con `"reclamado":false`.
2. Anotar `memoria_libre` y `memoria_minima`.
3. Registrar una aplicación y entrar a una junta: la luz cambia en unos 3 s.
4. Desconectar la corriente y volver a conectarla: la configuración sigue ahí y la aplicación reconecta sola.
5. Apagar el Wi-Fi de una computadora en junta: pasa a desconectada a los 30 s.
6. Conectar 10 clientes y volver a anotar la memoria. Si `memoria_minima` baja de unos 30 KB, reducir `MAX_CONEXIONES`.
7. Dejarlo 48 h y comprobar `uptime_s`, la memoria y que la luz no parpadee.

### 3. Aplicación

1. Recorrer la [guía de usuario](guia-usuario.md) de principio a fin en cada sistema.
2. Revisar el icono con barra clara y oscura, y en pantallas normales y HiDPI.
3. Suspender 5 minutos y reactivar: reconecta en unos 10 s.
4. Activar el inicio automático y reiniciar la sesión.
