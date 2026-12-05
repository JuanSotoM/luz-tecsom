# TAREA — Firmware `luz-esp32` (Rust, ESP32 clásico)

Especificación técnica para implementar. El alcance aprobado está en [ALCANCE.md](ALCANCE.md); el protocolo de las tiras, en [../../docs/HALLAZGOS_LUZ_LED.md](../../docs/HALLAZGOS_LUZ_LED.md).

## 0. Contexto mínimo del hardware
- Placa: LilyGO T-PCIE v1.2, ESP32-WROVER-E (con PSRAM; flash de 4 MB esperada), USB CH9102 → `/dev/ttyACM0`.
- Tiras: 2 × 30 LEDs tipo WS2812, orden **GRB**, MSB primero, 24 bits por LED. Reset: más de 50 µs en bajo.
- Tiempos medidos del controlador original: bit0 = alto 0.45 / bajo 1.1 µs; bit1 = alto 0.95 / bajo 0.93 µs; periodo de bit de unos 1.76 µs (≈ 568 kHz). Los 800 kHz estándar también funcionan, pero con el convertidor BSS138 parpadeaban.
- Salidas: **GPIO32 → tira 1**, **GPIO33 → tira 2** (por el convertidor BSS138). Pines libres para más líneas: 18, 19, 21, 22, 23.
- **No usar:** GPIO4 (PWRKEY del módem), 25/26/27 (módem), 12 (LED), 2/13/14/15 (tarjeta SD), 16/17 (PSRAM).
- Niveles que usa la app: los colores llegan como máximo a 0xD5 y el blanco a 0xA7. Consumo: unos 2.5 A a pleno blanco con 60 LEDs.

## 1. Toolchain y build
- Rust: canal `esp` instalado con `espup`, target `xtensa-esp32-espidf`, `build-std = ["std", "panic_abort"]`.
- Crates: `esp-idf-svc` (reexporta `esp-idf-hal` y `esp-idf-sys`), `embuild` (build.rs), `serde` + `serde_json`, `log`, `anyhow`.
- Linker: `ldproxy`. Para flashear: `espflash` (o `esptool` como respaldo).
- `sdkconfig.defaults`: pila principal de 16 KB o más, `CONFIG_HTTPD_MAX_REQ_HDR_LEN=1024`, `CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y`, `CONFIG_ESPTOOLPY_FLASHSIZE_4MB=y`, tabla de particiones propia, `CONFIG_ESP_WIFI_*` por defecto, mDNS habilitado (componente `espressif/mdns`, si hace falta, por `[package.metadata.esp-idf-sys]` → `extra_components`).
- `partitions.csv` para 4 MB:
  ```
  # Name,   Type, SubType, Offset,   Size
  nvs,      data, nvs,     0x9000,   0x6000
  otadata,  data, ota,     0xf000,   0x2000
  phy_init, data, phy,     0x11000,  0x1000
  ota_0,    app,  ota_0,   0x20000,  0x1E0000
  ota_1,    app,  ota_1,   0x200000, 0x1E0000
  ```

## 2. Estructura del crate
```
luz-esp32/
  Cargo.toml  build.rs  rust-toolchain.toml  sdkconfig.defaults  partitions.csv
  .cargo/config.toml
  src/
    main.rs        arranque: NVS → config → LEDs → hilo de efectos (núcleo 1) → Wi-Fi → mDNS → HTTP → marcar OTA como válida
    estado.rs      tipos compartidos (ver §3) — FUENTE DE VERDAD de las interfaces
    efectos.rs     motor de efectos: lógica pura, sin dependencias de ESP-IDF; se prueba en el host
    leds.rs        trait SalidaLed + implementación SPI+DMA 4:1
    config.rs      persistencia en NVS (wifi, contraseña admin, último estado)
    wifi.rs        STA con respaldo en AP, reconexión, mDNS
    web.rs         servidor HTTP: rutas de la API y archivos estáticos
    ota.rs         recepción en streaming hacia EspOta
    web/index.html página única (HTML+CSS+JS sin dependencias externas), embebida con include_str!
    codificacion.rs  codificación pura WS2812 → SPI 4:1 (sin ESP-IDF; se prueba en el host)
  host-tests/      crate x86_64 (toolchain stable) que incluye estado.rs, efectos.rs y codificacion.rs con #[path]
                   → `cd host-tests && cargo test`
```
**Toolchain:** después de `espup install`, cargar el entorno con `. ~/export-esp.sh` y `. ~/.cargo/env` antes de `cargo` en la raíz del firmware. En `host-tests/` basta con `. ~/.cargo/env`.

## 3. Interfaces compartidas (`src/estado.rs`)
```rust
pub const LEDS_POR_TIRA: usize = 30;
pub const NUM_TIRAS: usize = 2;
pub type Rgb = [u8; 3];                     // r, g, b (el reordenamiento a GRB lo hace leds.rs)

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Efecto { Solido, Arcoiris, Marquee, ColorWater, Sirena, Ciclo, Respirar }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EstadoTira { pub efecto: Efecto, pub color: Rgb, pub velocidad: u8 /*0-100*/ }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Estado { pub encendido: bool, pub brillo: u8 /*0-255*/, pub tiras: [EstadoTira; NUM_TIRAS] }

pub type EstadoCompartido = std::sync::Arc<std::sync::Mutex<Estado>>;
```
- `efectos.rs`: `pub struct Motor { .. }`, con `Motor::new()` y `fn cuadro(&mut self, estado: &Estado, t_ms: u32) -> [[Rgb; LEDS_POR_TIRA]; NUM_TIRAS]`. Es determinista, función del tiempo y del estado. Aplica `brillo`, el tope de 0xD5 para colores y de 0xA7 para el blanco, y un desvanecido de unos 500 ms al encender y apagar.
- `leds.rs`: `pub trait SalidaLed { fn enviar(&mut self, tira: usize, pixeles: &[Rgb]) -> anyhow::Result<()>; }`. Hace el reordenamiento a GRB y la codificación SPI.

## 4. Especificación de cada módulo

### 4.1 `leds.rs` — SPI + DMA
- Un `SpiDeviceDriver` por tira: SPI2 (HSPI) → MOSI GPIO32 y SPI3 (VSPI) → MOSI GPIO33. Sin SCLK ni CS físicos, o asignados a pines libres que no se usen; `DmaChannel::Auto`.
- Reloj SPI: **2_272_727 Hz** (bit SPI de unos 0.44 µs). Codificación 4:1: bit 0 → `0b1000`, bit 1 → `0b1100`. Por cada byte de color salen 4 bytes SPI: 30 LEDs × 3 × 4 = 360 bytes por trama.
- Reset: se agregan unos 40 bytes de `0x00` al final (≈ 140 µs en bajo), o un retardo de 100 µs o más entre tramas.
- La salida MOSI en reposo debe quedar en bajo. Si el modo SPI deja la línea en alto, hay que usar el modo 0, mandar un byte 0x00 inicial o invertir.
- El buffer se prepara una vez y se reutiliza (sin asignaciones de memoria en cada cuadro).
- Hay que incluir un test unitario de host para la función pura `codificar(pixeles: &[Rgb], salida: &mut [u8])`.

### 4.2 `efectos.rs`
| Efecto | Comportamiento (decodificado de la app) |
|---|---|
| `solido` | Todos los LEDs con `color` |
| `arcoiris` | HSV que recorre la tira, un ciclo completo a lo largo de los 30 LEDs; la velocidad controla el desplazamiento |
| `marquee` | LED i encendido si `(i + paso) % 2 == 0`; `paso++` cada 100 ms a velocidad 50 (escalar con la velocidad) |
| `color_water` | Bloques de 10 LEDs de un color; paleta `[R, W, M, C, Y, B, G]` (W = 0xA7 por canal); avanza 1 LED cada ~15.6 ms a velocidad 50 |
| `sirena` | Mitad roja (0–14) / mitad azul (15–29), tira 2 en espejo; 3 destellos rojos, 3 azules y 3 blancos de 40 ms |
| `ciclo` | Rojo, verde, azul y blanco 5 s cada uno, luego el blanco se desvanece en 5 s, y repite |
| `respirar` | `color` × (0.5 − 0.5·cos), periodo de 2 a 8 s según la velocidad |
- `velocidad` va de 0 a 100. 50 es la velocidad "nominal" medida en la app.
- Hay que incluir tests de host: tope de nivel, alternancia de marquee, bloques de 10 en color_water, y apagado → todo en cero tras el desvanecido.

### 4.3 `config.rs` (NVS, espacio de nombres `"luz"`)
- Claves: `wifi_ssid`, `wifi_pass`, `admin_pass` (texto plano en v1; documentado), `estado` (JSON serializado de `Estado`).
- API: `Config::cargar(nvs) -> Config`, `guardar_wifi`, `guardar_admin`, `guardar_estado`. Al guardar el estado, esperar unos 2 s desde el último cambio (debounce) para no desgastar la flash.

### 4.4 `wifi.rs`
- `EspWifi` + `BlockingWifi`. Si hay SSID guardado: conectar como estación con 30 s de límite.
- Si no hay SSID o falla: **AP+STA mixto**, AP `Luz-XXXX` (XXXX = los últimos 4 dígitos hex de la MAC), canal 1, WPA2 con la clave `luz12345` (documentada) o abierto si así se configura. IP del AP: 192.168.71.1.
- Hilo de reconexión: cada 30 s reintenta como estación mientras está en AP.
- mDNS: nombre de host `luz`, servicio `_http._tcp` puerto 80.

### 4.5 `web.rs` (EspHttpServer)
- `GET /` → `index.html`.
- API (JSON, `Content-Type: application/json`):
  - `GET /api/estado` → `Estado`
  - `POST /api/encender` `{"encendido":bool}`
  - `POST /api/color` `{"tira":0|1|"todas","rgb":[r,g,b],"brillo"?:u8}` → pone el efecto `solido`
  - `POST /api/efecto` `{"tira":…,"nombre":Efecto,"velocidad"?:u8,"color"?:[r,g,b]}`
  - `POST /api/brillo` `{"brillo":u8}`
  - `GET /api/efectos` → lista de efectos con sus parámetros
  - `GET /api/info` → `{version, ip, rssi, modo:"sta"|"ap", heap_libre, uptime_s, particion}`
  - `GET /api/wifi` → `{ssid, conectado}` (sin la clave); `POST /api/wifi` `{"ssid","clave"}` → guarda y reconecta
  - `POST /api/admin` `{"actual","nueva"}`
  - `POST /api/ota` (binario) → `ota.rs`
  - `POST /api/reiniciar`
- **Autenticación:** todo POST requiere `Authorization: Basic` con usuario `admin`. Si todavía no hay contraseña de administrador, se permite solo `POST /api/admin` para fijarla, y la página lo pide.
- Errores: 400 con JSON inválido, 401 sin autenticación, 413 si el cuerpo es demasiado grande (más de 2 KB, salvo la OTA).

### 4.6 `ota.rs`
- `EspOta::initiate_update()`, escritura en bloques de 4 KB leídos de la petición, `complete()`, responder 200 y reiniciar a los 500 ms. Si hay error, `abort()` y responder 500.
- Al arrancar, en `main.rs`: una vez que el Wi-Fi y el HTTP están arriba (STA o AP), llamar `EspOta::mark_running_slot_valid()`. Si no se llega en 60 s, el bootloader hace rollback en el siguiente reinicio.
- Versión: `env!("CARGO_PKG_VERSION")`, expuesta en `/api/info`.

### 4.7 `web/index.html`
- Una sola página, sin CDNs (funciona en modo AP sin internet). Menos de 20 KB.
- Secciones: **Control** (encendido, brillo, por tira: selector de color, efecto y velocidad, y "aplicar a ambas"), **Wi-Fi** (SSID y clave), **Administración** (cambiar contraseña), **Actualización** (subir el `.bin` con barra de progreso vía XHR), **Info** (versión, IP, RSSI, memoria).
- Consulta `/api/estado` cada 2 s. Pide la contraseña de administrador una vez y la guarda en `sessionStorage`.
- Adaptada al celular (es el uso principal).

### 4.8 `main.rs` — hilos
- Hilo `efectos`: `ThreadSpawnConfiguration { pin_to_core: Some(Core::Core1), priority: 10, stack_size: 8192, .. }`. Ciclo a 50 fps: copia el `Estado` (con el lock lo más corto posible) → `Motor::cuadro` → `SalidaLed::enviar` para cada tira.
- Wi-Fi y HTTP en el núcleo 0, que es el valor por defecto de ESP-IDF para Wi-Fi.

## 5. Criterios de aceptación
1. `cargo build --release` compila sin warnings nuevos; `cargo test` de los efectos y de la codificación pasa en el host.
2. Fase 1: con Wi-Fi conectado, arcoíris en las dos tiras durante 10 min **sin parpadeo visible**.
3. Sin red configurada aparece `Luz-XXXX`; desde el celular se guarda la red y el ESP32 se conecta y se anuncia como `luz.local`.
4. `curl -u admin:… -X POST luz.local/api/color -d '{"tira":"todas","rgb":[255,0,0]}'` pone las tiras en rojo.
5. La OTA desde la web cambia la versión de `/api/info`. Un binario que nunca marca como válida su partición vuelve al anterior.

## 6. Reglas para quien implemente
- Las interfaces de `estado.rs` son el contrato: no cambiarlas sin coordinar.
- Cada módulo vive en su propio archivo; no tocar archivos de otro módulo.
- No flashear la placa: la integración y las pruebas en el hardware las hace el orquestador.
- Comprobar con `cargo check` (y `cargo test` en el host donde aplique) antes de entregar.
