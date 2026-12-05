# luz-esp32 — Alcance y viabilidad

Firmware en **Rust** para controlar las tiras LED WS2812 de la luz (ver [../../docs/HALLAZGOS_LUZ_LED.md](../../docs/HALLAZGOS_LUZ_LED.md)) desde una LilyGO T-PCIE (ESP32-WROVER-E), con servidor web, API en red y actualización por Wi-Fi.

Estado: **borrador para aprobación**. Todavía no hay código.

---

## 1. Requisitos (pedidos por el usuario)

| # | Requisito | Cómo se cumple |
|---|---|---|
| R1 | Actualizable por Wi-Fi (OTA) | Subida del `.bin` desde la página web o por `POST /api/ota`, con dos particiones OTA y vuelta atrás automática si la versión nueva no arranca bien |
| R2 | Servidor web de configuración | Página HTML embebida en el firmware y servida por el propio ESP32 |
| R3 | API en red para controlar los colores | API REST con JSON (§4) |
| R4 | Encender, apagar y controlar desde la web | La página usa la misma API: encendido, color, brillo y efecto, por tira |
| R5 | Administrar la clave Wi-Fi desde la web | Formulario de Wi-Fi que la guarda en NVS. Si no hay red configurada, o no conecta, el ESP32 levanta su propio punto de acceso para configurarlo |

## 2. Viabilidad

### 2.0 Chip objetivo — DECIDIDO: ESP32 clásico (Xtensa, doble núcleo)
- El desarrollo y la **versión final** usan el **ESP32 normal**. Se evaluó el ESP32-C3 y se descartó para la versión 1: tiene un solo núcleo y solo 2 salidas con DMA (un SPI y un I2S), lo que no deja margen si las líneas KEY terminan necesitando 4 salidas.
- El ESP32 clásico ofrece 4 salidas con DMA (SPI2, SPI3, I2S0 e I2S1) y doble núcleo: núcleo 0 para red y núcleo 1 para el motor de efectos.
- No se mantiene compatibilidad con otros chips. Aun así, el driver de LEDs queda detrás de un trait (`SalidaLed`) para no acoplar los efectos al periférico.

### 2.1 Hardware — VIABLE
- **Placa:** LilyGO T-PCIE v1.2, módulo **ESP32-WROVER-E**. Por la serigrafía `MGN4R8` del módulo debería tener **4 MB de flash y 8 MB de PSRAM**. *Pendiente de confirmar con `esptool flash-id`: la placa estaba desconectada al revisar.*
- **4 MB alcanzan para OTA:** dos particiones de aplicación de unos 1.9 MB cada una. Un firmware Rust con Wi-Fi, servidor HTTP y OTA pesa normalmente entre 1.0 y 1.6 MB.
- **Wi-Fi solo de 2.4 GHz.** El ESP32 no se conecta a redes de 5 GHz.
- **Salida de LEDs:** GPIO32 → tira 1 y GPIO33 → tira 2, a través del convertidor BSS138 (ya probado). Hay pines libres (18, 19, 21, 22, 23) si se usan también las líneas KEY.
- **Alimentación:** 60 LEDs al máximo de la app piden unos 2.5 A a 5 V, así que hace falta una fuente externa. El firmware limitará el brillo total (§5).

### 2.2 Riesgo técnico principal: Wi-Fi contra la señal de los LEDs
- En el ESP32 clásico, el **RMT no tiene DMA**. Una trama de 30 LEDs son 720 símbolos y no cabe en la memoria del RMT, así que el driver la va rellenando con interrupciones. Con Wi-Fi activo, esas interrupciones pueden retrasarse y **corromper las tramas**. Eso se ve como parpadeos, el mismo síntoma que ya tuvimos.
- **Mitigación elegida: generar la señal con SPI + DMA** en lugar del RMT. Cada bit de LED se codifica como 4 bits SPI a ≈ 2.27 MHz (un bit SPI = 0.44 µs):
  - bit 0 → `1000` = alto 0.44 µs / bajo 1.32 µs
  - bit 1 → `1100` = alto 0.88 µs / bajo 0.88 µs
  - periodo de bit de 1.76 µs ≈ **568 kHz**: **coincide casi exactamente con los tiempos medidos del controlador original** (alto 0.45/0.95 µs, periodo 1.76 µs).
  - El DMA envía la trama completa sin depender de interrupciones, así que el Wi-Fi no la afecta. El ESP32 tiene dos controladores SPI libres (SPI2 y SPI3), uno por tira, y su salida MOSI se puede asignar a GPIO32 y GPIO33.
- **Respaldo:** el RMT con la máxima memoria por canal (4 bloques) y su interrupción en el núcleo 1, con el Wi-Fi en el núcleo 0.
- Se valida en la **Fase 1**, antes de construir lo demás.

### 2.3 Software y toolchain — VIABLE, con instalación pesada
- **Stack elegido:** `esp-idf-svc` / `esp-idf-hal` (Rust `std` sobre ESP-IDF). Trae drivers listos de Wi-Fi (STA + AP), servidor HTTP, OTA (`EspOta`), NVS, mDNS y SPI con DMA.
  - Alternativa descartada: `esp-hal` + `esp-wifi` (`no_std`, embassy). Es más liviana, pero para servidor HTTP + OTA + NVS habría que armar más piezas a mano.
- **El ESP32 clásico usa arquitectura Xtensa** y necesita la toolchain de Rust de Espressif, que se instala con `espup`.

**Estado de esta PC** (Ubuntu 24.04, 8 núcleos, 19 GB de RAM, **96 GB libres**):

| Herramienta | Estado | Cómo se instala |
|---|---|---|
| rustup / cargo / rustc | **Falta** | `rustup.rs` (usuario, sin sudo) |
| espup (Rust Xtensa + LLVM/libclang) | **Falta** | `cargo install espup` y luego `espup install` (unos 2 GB) |
| ldproxy, espflash | **Falta** | `cargo install ldproxy espflash` |
| ESP-IDF (C, Python, cmake, ninja) | **Falta** | Lo descarga solo `embuild` en la primera compilación (unos 2–3 GB) |
| libudev-dev | **Falta** | `sudo apt install libudev-dev` (para compilar espflash) |
| git, python3 + venv, pkg-config, libssl-dev | OK | — |

- **Coste:** unos 5 GB de disco y, la primera vez, entre 15 y 30 minutos de descarga y compilación. Las compilaciones siguientes tardan 1–2 minutos.
- Para la primera instalación hace falta **una contraseña de sudo** (libudev-dev). Lo demás se instala en `~/.cargo`, `~/.rustup` y `~/.espressif`, sin tocar el sistema.

**Veredicto: el proyecto es viable.** El único riesgo serio (parpadeo con Wi-Fi) tiene una mitigación concreta que se prueba primero.

## 3. Arquitectura

```
┌──────────────── ESP32-WROVER-E ─────────────────┐
│ Núcleo 0: Wi-Fi + HTTP server + API + OTA       │
│ Núcleo 1: motor de efectos (50 fps)             │
│   estado compartido (Mutex) <-> API             │
│   ├─ SPI2 + DMA → GPIO32 → BSS138 → tira 1      │
│   └─ SPI3 + DMA → GPIO33 → BSS138 → tira 2      │
│ NVS: wifi, contraseña admin, último estado      │
│ Flash: ota_0 / ota_1 (rollback)                 │
└─────────────────────────────────────────────────┘
```

**Módulos del crate:**
- `leds`: codificación GRB → SPI 4:1 y envío por DMA; límite de brillo y corriente.
- `efectos`: sólido, apagado con desvanecido, arcoíris, marquee, color water, sirena, ciclo. Son los que ya decodificamos de la app.
- `wifi`: conexión como estación; si falla, punto de acceso de respaldo; anuncio mDNS `luz.local`.
- `web`: servidor HTTP, página embebida (HTML/JS/CSS en el binario) y API.
- `ota`: recepción por streaming, validación y marcado de la versión como buena.
- `config`: lectura y escritura en NVS.

## 4. API (borrador)

Base: `http://luz.local/api` (o la IP). Todo en JSON.

| Método | Ruta | Cuerpo / respuesta |
|---|---|---|
| GET | `/api/estado` | `{encendido, brillo, tiras:[{id, color:[r,g,b], efecto, velocidad}]}` |
| POST | `/api/encender` | `{"encendido": true}` — enciende o apaga con desvanecido |
| POST | `/api/color` | `{"tira": 1\|2\|"todas", "rgb": [255,0,0], "brillo": 0-255}` |
| POST | `/api/efecto` | `{"tira": …, "nombre": "arcoiris", "velocidad": 0-100, "color": [r,g,b]?}` |
| GET | `/api/efectos` | lista de efectos disponibles y sus parámetros |
| GET | `/api/info` | versión, IP, señal Wi-Fi, memoria libre, tiempo encendido |
| GET/POST | `/api/wifi` | ver la red actual / guardar `{"ssid","clave"}` y reconectar |
| POST | `/api/ota` | cuerpo binario `.bin` → flashea en la otra partición y reinicia |
| POST | `/api/reiniciar` | reinicia el ESP32 |

- **Seguridad:** todas las rutas que modifican algo (POST) piden una **contraseña de administrador** (HTTP Basic Auth). La contraseña se configura en el primer arranque y se puede cambiar desde la web.
- **Sin HTTPS en la versión 1:** solo red local; queda documentado como limitación.
- En vez de recargar la página, se consulta `/api/estado` cada 1–2 s. WebSocket queda fuera de la versión 1.

## 5. Comportamiento

- **Primer arranque, o sin Wi-Fi configurado:** el ESP32 crea su red `Luz-XXXX` (abierta o con clave fija impresa en el log) y sirve la página de configuración en `http://192.168.71.1`.
- **Si la red guardada no conecta en unos 30 s:** levanta el punto de acceso de respaldo y sigue reintentando la red guardada.
- **Al reiniciar** restaura el último estado: encendido, color, efecto y brillo.
- **Límite de corriente configurable** (por defecto unos 2 A). Si se pasa, baja el brillo global. Por defecto el nivel máximo de color es 0xD5, igual que la app.
- **OTA con vuelta atrás:** si la versión nueva no llega a conectarse a Wi-Fi y a levantar el servidor en unos 60 s, el ESP32 vuelve a la versión anterior.

## 6. Fuera de alcance (versión 1)

HTTPS; integración con Home Assistant/MQTT (posible en la versión 2); app móvil nativa; control por la app original; sincronizar con música; más de 2 tiras o más de 30 LEDs por tira (se deja configurable en el código, sin interfaz).

## 7. Plan por fases

| Fase | Entregable | Criterio de aceptación |
|---|---|---|
| 0 | Toolchain instalada y "hola mundo" Rust flasheado | El ESP32 imprime por serial desde Rust |
| 1 | Driver SPI+DMA de LEDs + efectos básicos, **con Wi-Fi conectado** | Las dos tiras muestran colores y arcoíris **sin parpadeo** durante 10 min |
| 2 | Wi-Fi STA/AP + NVS + página de configuración de Wi-Fi | Cambiar de red desde la web; sin red, aparece el punto de acceso |
| 3 | API REST + página de control | Encender, apagar, color, brillo y efecto por tira, desde la web y con `curl` |
| 4 | OTA con vuelta atrás + contraseña de administrador | Actualizar desde la web; una versión defectuosa vuelve sola a la anterior |
| 5 | Pulido y documentación | README con la instalación, la API y la recuperación por USB |

## 8. Decisiones pendientes

0. ~~Chip objetivo~~ → **ESP32 clásico** (decidido, ver §2.0).
1. **¿Qué hacen las líneas KEY de cada tira?** Falta la prueba de 4 colores. Si son entradas de respaldo (tipo WS2813), basta con 2 salidas; si no, harían falta 4. El ESP32 clásico cubre las 4 con DMA (SPI2, SPI3, I2S0 e I2S1).
2. **El nombre en la red** (`luz.local`) y el nombre del punto de acceso.
3. **¿La contraseña de administrador es obligatoria desde el inicio?** Se recomienda que sí.
4. **¿Se permite instalar la toolchain (unos 5 GB, más `sudo apt install libudev-dev`)?**
