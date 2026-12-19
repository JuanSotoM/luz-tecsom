# Luzly

Una luz compartida que muestra si hay alguien en junta. Cada computadora detecta cuándo se usan la cámara o el micrófono y se lo dice a un ESP32, que calcula el estado de la oficina y elige el color. Todo ocurre en la red local.

| Situación | Luz |
|---|---|
| Todos libres | Color libre (compartido) |
| Una persona en junta | El color de esa persona |
| Dos o más | Color de junta múltiple (compartido) |
| No se puede confirmar | Ámbar que pulsa |
| Nadie conectado | Apagada |

## Empezar

- **Usar la aplicación:** [guía de usuario](docs/guia-usuario.md) · [instalación](docs/instalacion.md)
- **Preparar la luz:** [firmware](docs/firmware.md)

## Carpetas

| Carpeta | Contenido |
|---|---|
| [`nucleo/`](nucleo) | Protocolo y lógica de estado (Rust), compartidos por el firmware y la aplicación |
| [`firmware/`](firmware) | Firmware del ESP32 (Rust, ESP-IDF) |
| [`desktop/`](desktop) | Aplicación para macOS, Windows y Linux (Rust) |
| [`docs/`](docs) | Documentación |
| [`herramientas/`](herramientas) | Sketches y capturas de la ingeniería inversa original |

## Documentación

| | |
|---|---|
| [Arquitectura y decisiones](docs/arquitectura.md) | Componentes, hilos, persistencia, reconexión, seguridad |
| [Protocolo](docs/protocolo.md) | Mensajes, revisiones, sesiones, límites y errores |
| [Reglas de estado y color](docs/reglas-estado.md) | Qué muestra la luz en cada caso |
| [Detección](docs/deteccion.md) | Cómo funciona y qué no puede detectar en cada sistema |
| [API HTTP del equipo](firmware/docs/API.md) | Administración, Wi-Fi, OTA y modo manual. También en `http://luz.local/api` |
| [Pruebas](docs/pruebas.md) | Qué está probado, qué solo compila y qué falta validar |
| [Hallazgos del hardware](docs/HALLAZGOS_LUZ_LED.md) | Ingeniería inversa del protocolo de los LED |

## Desarrollo

Sin la placa, con el simulador:

```bash
cd desktop && cargo run --example simulador
```

En otra terminal, con una carpeta de ajustes aparte para no tocar los tuyos:

```bash
cd desktop && LUZLY_DIR=/tmp/luz-prueba cargo run
```

La dirección del simulador es `127.0.0.1:8080`.

```bash
cd nucleo && cargo test --all-features
```

```bash
cd desktop && cargo test
```
