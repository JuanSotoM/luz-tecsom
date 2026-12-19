# Firmware

ESP32 clásico (Xtensa, doble núcleo), 4 MB de flash, dos tiras WS2812 de 30 LED en GPIO32 y GPIO33. Rust con `std` sobre ESP-IDF v5.5.5. El análisis del firmware anterior (0.3.0) está en [analisis/01-repositorio.md](analisis/01-repositorio.md); la API, en [firmware/docs/API.md](../firmware/docs/API.md).

## Qué cambió en la 0.4.0

| Módulo | Cambio |
|---|---|
| `centro.rs` (nuevo) | Une la lógica central con WebSocket, la luz y NVS |
| `luz.rs` (nuevo) | Traduce el estado general a lo que muestran las tiras |
| `web.rs` | API v1, clave del dispositivo, rutas de color solo en modo manual. La página y la documentación se sirven desde la flash, sin copias en RAM |
| `config.rs` | Guarda la configuración del servidor central. Ya no guarda el estado de la luz |
| `wifi.rs` | Anuncia `_luzly._tcp` con su identificador |
| `web/index.html` | Pestaña *Oficina* con los usuarios; el control de colores pasa a *Manual* |
| `efectos`, `leds`, `codificacion`, `ota` | Sin cambios |

### Impacto sobre lo que ya existía

- **La API key fija dejó de existir.** Scripts y atajos que la usaran deben usar la clave del dispositivo.
- **La aplicación Electron anterior (Luz Tecsom 1.x) deja de controlar la luz**: usa `/api/color` y `/api/encender`, que ahora responden `409`. Hay que sustituirla en todas las computadoras.
- La tabla de particiones no cambia: se puede actualizar por OTA. La red Wi-Fi guardada se conserva.

## Compilar

Una sola vez:

```bash
cargo install espup ldproxy espflash
```

```bash
espup install --targets esp32
```

Después, con el entorno de `espup` cargado (`. ~/export-esp.sh`):

```bash
cd firmware && cargo build --release
```

La primera compilación descarga ESP-IDF en `~/.espressif` (varios GB).

> En macOS, la ruta del proyecto **no puede estar en `/tmp`** y ESP-IDF no admite espacios en la ruta. No definas `CARGO_TARGET_DIR` fuera de `firmware/`: no encontraría `sdkconfig.defaults` y fallaría por falta de `ws` y `mdns`.

Las pruebas que no necesitan la placa:

```bash
cd firmware/host-tests && cargo test --target aarch64-apple-darwin
```

En Linux x86-64 basta `cargo test`.

## Instalar o actualizar

Genera la imagen:

```bash
espflash save-image --chip esp32 target/xtensa-esp32-espidf/release/luz-esp32 luz-esp32-0.4.0.bin
```

**Por red (OTA)**, desde la página del dispositivo con *Subir firmware*. Desde la 0.3.0 se usa la página antigua, que ya lleva su clave. Si el firmware nuevo no logra levantar la red y el servidor, el equipo vuelve al anterior en el siguiente reinicio.

**Por USB**:

```bash
cd firmware && cargo run --release
```

Después de actualizar, define la clave: la primera persona que se registre con la aplicación, o que entre en `http://luz.local`.

Para volver a la 0.3.0 basta subir su imagen. Esa versión ignora las entradas nuevas de NVS.

## Cómo funciona por dentro

| Hilo | Tarea |
|---|---|
| `esp_http_server` | Atiende HTTP y WebSocket. Nunca espera a otro cliente: solo encola |
| `difusor` | Envía a los clientes. Si la cola (64) se llena, descarta; el cliente lo nota por la revisión y se resincroniza |
| `centro` | Cada segundo vence sesiones y guarda la configuración si cambió |
| `efectos` | Pinta las tiras a 50 fps, en el núcleo 1 |

## Límites

| Recurso | Valor | Origen |
|---|---|---|
| Imagen | 1,499,824 bytes, 76 % de la partición (la 0.3.0: 1,386,304) | Medido al compilar |
| Sockets | 16 en total: 10 WebSocket, 3 HTTP, 3 que reserva el servidor | `sdkconfig.defaults` |
| Usuarios | 16, menos de 400 bytes cada uno en NVS | Comprobado en las pruebas |
| RAM libre con 10 clientes | **Sin medir** | Requiere la placa: `GET /api/v1/info` → `memoria_libre` y `memoria_minima` |

Diez conexiones es una elección prudente, no un máximo comprobado en hardware.
