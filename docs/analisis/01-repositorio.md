# A1 — Análisis del repositorio y del firmware

Fuente de hechos sobre el repositorio `luz-tecsom` para el resto de tareas. Rama analizada: `desarrollo/app-escritorio` (idéntica a `origin/main` en el commit `a685909`, más `TAREAS_SUBAGENTES.md` y `docs/ESPECIFICACION.md` sin versionar).

Convenciones de este documento:

- Las rutas son relativas a la raíz del repo. `archivo:N` = línea N.
- **[código]** = leído directamente en el repo. **[dep]** = leído en el código fuente de la dependencia fijada en `firmware/Cargo.lock` (se descargaron los `.crate` de `esp-idf-svc 0.54.2`, `embedded-svc 0.29.0` y `esp-idf-hal 0.48.0` y se comprobó su SHA-256 contra el lockfile). **[ESP-IDF]** = comportamiento conocido de ESP-IDF que **no** se pudo comprobar aquí (no hay toolchain ni fuentes de ESP-IDF en esta máquina): tratar como pendiente de validación.
- El firmware **no se compiló** (no hay toolchain Xtensa). Nada de lo que sigue procede de una ejecución en hardware.

---

## 0. Resumen ejecutivo

1. El firmware **ya está escrito en Rust** (`std` sobre ESP-IDF v5.5.5, crate `esp-idf-svc 0.54.2`), para **ESP32 clásico** (Xtensa, doble núcleo), target `xtensa-esp32-espidf`. Versión `0.3.0`.
2. La luz son **2 tiras WS2812 de 30 LEDs (GRB), independientes**, en GPIO32 y GPIO33, generadas por SPI+DMA. No es «un LED RGB»: son 60 píxeles direccionables en dos líneas.
3. Servidor HTTP: `EspHttpServer` (envoltorio de `esp_http_server` de ESP-IDF), puerto 80, sin TLS, **5 sockets abiertos como máximo**, purga LRU activada, pila de 10 240 bytes, 16 rutas registradas de 24 posibles.
4. **WebSocket no está habilitado** en el build actual: el módulo `ws` de `esp-idf-svc` existe en la versión fijada, pero exige `CONFIG_HTTPD_WS_SUPPORT=y`, que no está en `sdkconfig.defaults`. Habilitarlo es una línea de configuración (requiere recompilar). Las respuestas HTTP se envían por trozos (`httpd_resp_send_chunk`), así que SSE es técnicamente escribible, pero no hay API de handlers asíncronos en el crate: un handler que no retorna ocupa la tarea del servidor.
5. Autenticación actual: **una única API key fija en el código fuente**, que además el propio firmware entrega sin autenticación en `GET /`, `GET /api` y `GET /api.md`. Los GET son públicos. No hay usuarios ni sesiones.
6. Cinco endpoints cambian la luz directamente: `POST /api/encender`, `/api/color`, `/api/efecto`, `/api/brillo`, `/api/oficina`. La página web embebida (`GET /`) es un cliente de control manual que los usa.
7. `POST /api/oficina` ya modela «libre» (blanco) y «en_junta» (rojo), pero como un único valor global de último escritor: no hay noción de usuario.
8. Persistencia: **solo NVS**, espacio de nombres `luz`, claves `wifi_ssid`, `wifi_pass` y `estado` (JSON). No hay SPIFFS ni LittleFS. Partición NVS de 24 KB.
9. El `Estado` de la luz se guarda en flash 2 s después de **cualquier** cambio y se restaura al arrancar. Con el diseño nuevo, cada cambio de color por junta acabaría en flash y un reinicio mostraría el último color: ambas cosas chocan con ESPEC §13 y §14.
10. Concurrencia: hilos `std::thread` (pthread sobre FreeRTOS) y `Arc<Mutex<…>>`; un canal `mpsc` hacia el supervisor Wi-Fi. No hay runtime asíncrono.
11. Escritura a los LED: un hilo fijado al núcleo 1 lee una copia del `Estado` cada 20 ms (50 fps), calcula el cuadro y lo envía. Cambiar la luz = escribir en el `Mutex<Estado>`; nadie más toca el hardware.
12. Red: STA con respaldo en AP+STA (`Luz-XXXX`, IP 192.168.71.1), credenciales por `POST /api/wifi`. No hay portal cautivo (no hay DNS que capture).
13. mDNS ya funciona: hostname `luz` (`luz.local`), servicio `_http._tcp` puerto 80, TXT `path=/`. El hostname es fijo, sin identificador por dispositivo.
14. OTA ya funciona: `POST /api/ota` con el `.bin` de la app, dos slots de 1,875 MB, rollback del bootloader. La OTA no cambia la tabla de particiones.
15. Flash de 4 MB; quedan sin asignar 128 KB al final y 56 KB antes de `ota_0`. PSRAM no está habilitada en el build.
16. No hay reloj de pared (ni SNTP ni RTC): solo tiempo monótono desde el arranque.
17. Reutilizable tal cual: `codificacion`, `leds`, `efectos`, `wifi`, `ota`, el patrón `Estado` + hilo de efectos, los ayudantes de JSON/errores de `web.rs`, las pruebas de host.
18. Estorba: la API key compartida y pública, la persistencia automática del `Estado`, los cinco endpoints de control directo, el límite de 5 sockets, y que el escaneo Wi-Fi y la OTA bloquean el servidor.
19. Las pruebas de host pasan en esta máquina (29 pruebas) solo si se fuerza el target, porque la configuración del crate apunta a Linux x86_64.
20. `firmware/docs/ALCANCE.md` y `firmware/docs/TAREA.md` están desactualizados respecto al código; `firmware/docs/API.md` y el código son la referencia.

---

## 1. Estructura del repositorio

| Ruta | Contenido |
|---|---|
| `README.md` | Índice de carpetas (`README.md:5-10`). No tiene instrucciones de build. |
| `docs/HALLAZGOS_LUZ_LED.md` | Ingeniería inversa del protocolo de la luz. |
| `docs/ESPECIFICACION.md`, `TAREAS_SUBAGENTES.md` | Añadidos en esta rama, sin versionar. |
| `firmware/` | Crate Rust `luz-esp32` (`firmware/Cargo.toml:2-4`). |
| `firmware/src/` | `main.rs` (152 líneas), `web.rs` (512), `wifi.rs` (534), `efectos.rs` (411), `ota.rs` (188), `config.rs` (176), `leds.rs` (130), `estado.rs` (75), `codificacion.rs` (65), `web/index.html` (436), `web/api.html` (121). |
| `firmware/docs/` | `API.md` (documentación viva del API), `ALCANCE.md` y `TAREA.md` (documentos de planificación, desactualizados; ver §12). |
| `firmware/host-tests/` | Crate `luz-host-tests` que reutiliza por `#[path]` los módulos puros `estado`, `efectos` y `codificacion` (`firmware/host-tests/src/lib.rs:2-7`). |
| `herramientas/` | Sketches Arduino (`*.ino`), scripts Python de captura por serie y capturas de la app original. No forman parte del firmware. |

No existen: `.github/`, CI, scripts de build o despliegue, `Makefile`, carpeta `desktop/`. Historial: 3 commits (2026-12-05 a 2026-12-07).

`.gitignore:1-7` excluye `firmware/target`, `firmware/host-tests/target`, `firmware/.embuild`, `firmware/dist` y otros artefactos.

---

## 2. Sistema de build, dependencias y despliegue

### 2.1 Toolchain y target

| Dato | Valor | Fuente |
|---|---|---|
| Lenguaje | Rust, edición 2024 | `firmware/Cargo.toml:4` |
| Canal de Rust | `esp` (toolchain Xtensa de Espressif, instalada con `espup`) | `firmware/rust-toolchain.toml:2`, `firmware/docs/TAREA.md:14` |
| Target | `xtensa-esp32-espidf` | `firmware/.cargo/config.toml:2` |
| `build-std` | `std`, `panic_abort` | `firmware/.cargo/config.toml:10` |
| MCU | `esp32` | `firmware/.cargo/config.toml:13` |
| ESP-IDF | `v5.5.5`, instalado globalmente en `~/.espressif` | `firmware/.cargo/config.toml:14-16`, `firmware/components_esp32.lock:15` |
| Linker | `ldproxy` | `firmware/.cargo/config.toml:5` |
| `build.rs` | `embuild::espidf::sysenv::output()` | `firmware/build.rs:2` |
| Perfiles | release `opt-level = "s"`; dev `opt-level = "z"` con debug | `firmware/Cargo.toml:20-25` |

### 2.2 Dependencias con versión (fijadas en `firmware/Cargo.lock`)

| Crate | Versión | Notas |
|---|---|---|
| `esp-idf-svc` | 0.54.2 | Directa (`firmware/Cargo.toml:8`). Features por defecto: `std`, `binstart`. |
| `esp-idf-hal` | 0.48.0 | Transitiva, reexportada por `esp-idf-svc`. |
| `esp-idf-sys` | 0.39.0 | Transitiva. |
| `embedded-svc` | 0.29.0 | Transitiva. |
| `embuild` | 0.33.7 | Build (`firmware/Cargo.toml:14`). |
| `serde` / `serde_json` | 1.0.229 / 1.0.154 | `firmware/Cargo.toml:10-11` |
| `anyhow` / `log` | 1.0.105 / 0.4.35 | `firmware/Cargo.toml:7,9` |
| Componente ESP-IDF `espressif/mdns` | pedido `1.8`, resuelto `1.8.2` | `firmware/Cargo.toml:32-33`, `firmware/components_esp32.lock:2-11` |

Feature propia del crate: `mdns`, activada por defecto (`firmware/Cargo.toml:27-29`).

### 2.3 `sdkconfig.defaults` completo

`firmware/sdkconfig.defaults:2-14` solo fija: pila de la tarea principal 16 384; pila por defecto de pthread 8 192; flash de 4 MB; `CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y`; `CONFIG_HTTPD_MAX_REQ_HDR_LEN=1024`; `CONFIG_HTTPD_MAX_URI_LEN=512`; log a nivel INFO.

**No** aparecen: `CONFIG_HTTPD_WS_SUPPORT`, `CONFIG_SPIRAM*`, `CONFIG_LWIP_MAX_SOCKETS`, `CONFIG_ESP_HTTPS_SERVER_ENABLE`, ni ninguna opción de Wi-Fi o mDNS. Todo lo demás queda en los valores por defecto de ESP-IDF v5.5.5.

### 2.4 Build, flasheo y despliegue documentados

- **Entorno:** tras `espup install`, cargar `. ~/export-esp.sh` y `. ~/.cargo/env` antes de `cargo` en `firmware/` (`firmware/docs/TAREA.md:47`). Herramientas necesarias: `espup`, `ldproxy`, `espflash`, y `libudev-dev` en Linux (`firmware/docs/ALCANCE.md:50-56`). Coste estimado por el autor: unos 5 GB y 15–30 min la primera vez (`firmware/docs/ALCANCE.md:59`).
- **Compilar:** `cargo build --release` en `firmware/` (`firmware/docs/TAREA.md:136`).
- **Flashear por USB:** el runner de cargo es `espflash flash --monitor --flash-size 4mb --partition-table partitions.csv` (`firmware/.cargo/config.toml:6`), es decir, `cargo run`. La tabla de particiones la escribe `espflash`, no el build de ESP-IDF (`firmware/sdkconfig.defaults:6-7`).
- **Desplegar por red (OTA):** `curl -H "X-API-Key: $KEY" --data-binary @dist/luz-esp32-0.2.0.bin http://luz.local/api/ota` (`firmware/docs/API.md:320`) o el botón «Subir firmware» de la página (`firmware/src/web/index.html:392-393`).
- **Hueco:** el repo no documenta cómo se genera el `.bin` de `dist/` (la carpeta está en `.gitignore:6`). Presumiblemente `espflash save-image`, pero no consta en ningún archivo.
- El puerto serie documentado es `/dev/ttyACM0` (Ubuntu) (`firmware/docs/TAREA.md:6`); el desarrollo original se hizo en Linux, no en macOS.
- **Diagnóstico por serie:** el firmware imprime una línea `RED: modo=… ip=… url=…` al cambiar la red y cada 60 s (`firmware/src/main.rs:61-74`, `:79-91`), y acepta los comandos `ip`, `info` o `red` por la consola serie (`firmware/src/main.rs:94-112`).

---

## 3. Hardware

### 3.1 Placa y chip

| Dato | Valor | Fuente | Certeza |
|---|---|---|---|
| Chip | ESP32 clásico (Xtensa, doble núcleo). Decisión explícita; se descartó el ESP32-C3. | `firmware/docs/ALCANCE.md:21-24` | Confirmado por la configuración del build (`firmware/.cargo/config.toml:2,13`). |
| Placa de desarrollo | LilyGO T-PCIE v1.2, módulo ESP32-WROVER-E, puente USB CH9102 | `docs/HALLAZGOS_LUZ_LED.md:29-31` | Documentado por el autor. |
| Flash | 4 MB | `firmware/sdkconfig.defaults:5`, `firmware/.cargo/config.toml:6` | El build asume 4 MB. El tamaño físico figura como «pendiente de confirmar con `esptool flash-id`» (`firmware/docs/ALCANCE.md:27`). |
| PSRAM | El módulo «debería» tener 8 MB (`firmware/docs/ALCANCE.md:27`) | — | **No habilitada**: no hay `CONFIG_SPIRAM` en `sdkconfig.defaults`. El firmware solo usa la RAM interna. |
| Wi-Fi | Solo 2,4 GHz | `firmware/docs/ALCANCE.md:29` | — |
| Pines prohibidos en esta placa | GPIO4 (PWRKEY del módem), 25/26/27 (módem), 12 (LED), 2/13/14/15 (SD), 16/17 (PSRAM) | `docs/HALLAZGOS_LUZ_LED.md:33`, `firmware/docs/TAREA.md:10` | — |
| Pines libres | 18, 19, 21, 22, 23 | `firmware/docs/TAREA.md:9` | — |

La RAM total disponible para el heap no figura en el repo. `GET /api/info` devuelve `heap_libre` en ejecución (`firmware/src/web.rs:498,507`); el valor `151234` de `firmware/docs/API.md:151` es un ejemplo de documentación, no una medición registrada.

### 3.2 La luz

| Dato | Valor | Fuente |
|---|---|---|
| Conector de la luz | 4 pines: V+, KEY, SDATA, V− | `docs/HALLAZGOS_LUZ_LED.md:1` |
| Tipo de LED | WS2812/WS2811: un hilo, ancho de pulso, 800 kHz nominal, 24 bits por LED, 8 bits por canal | `docs/HALLAZGOS_LUZ_LED.md:12-15` |
| Orden de color | **GRB**, MSB primero | `docs/HALLAZGOS_LUZ_LED.md:14`, evidencia en `:72-77` |
| Reset de trama | línea en bajo más de 50 µs | `docs/HALLAZGOS_LUZ_LED.md:16` |
| Topología | **2 tiras de 30 LEDs**, cada una con su propia línea de datos (SDATA = tira 1, KEY = tira 2). No están en cadena ni en paralelo; solo comparten alimentación. | `docs/HALLAZGOS_LUZ_LED.md:20-21`, `:135` |
| Alimentación | 5 V; unos 2,5 A a pleno blanco con 60 LEDs; no se puede alimentar desde USB | `docs/HALLAZGOS_LUZ_LED.md:17,86`, `firmware/docs/ALCANCE.md:31` |
| Adaptación de nivel | Convertidor bidireccional BSS138 (3V3 ↔ 5 V). Flancos de subida lentos; a 800 kHz estándar las tiras parpadeaban. | `docs/HALLAZGOS_LUZ_LED.md:36-41`, `firmware/docs/TAREA.md:8` |
| Controlador original | Debe estar desconectado de SDATA para que el ESP32 controle la tira | `docs/HALLAZGOS_LUZ_LED.md:23,54` |
| Niveles de la app original | máximo 0xD5 por canal en colores y 0xA7 en blanco | `firmware/docs/TAREA.md:11`, `docs/HALLAZGOS_LUZ_LED.md:82-87` |

Nota: la tabla de resumen de `docs/HALLAZGOS_LUZ_LED.md:19` aún dice «Nº de LEDs: desconocido»; lo corrige la fila siguiente y la sección 6 (`:21`, `:135`). El dato vigente es 30 + 30.

### 3.3 Driver de los LED en el firmware

- Constantes: `LEDS_POR_TIRA = 30`, `NUM_TIRAS = 2` (`firmware/src/estado.rs:5-6`).
- Tira 0: SPI2 (HSPI), MOSI en GPIO32. Tira 1: SPI3 (VSPI), MOSI en GPIO33 (`firmware/src/leds.rs:4-5`, `:103-104`; `firmware/src/main.rs:41`). Sin SCLK, MISO ni CS físicos (`firmware/src/leds.rs:45-50`, `:60`).
- SPI con DMA, modo 0, MSB primero, solo escritura, por interrupciones (`firmware/src/leds.rs:49-59`).
- Reloj SPI de 2 272 727 Hz; cada bit de LED son 4 bits SPI (bit 0 = `1000`, bit 1 = `1100`), periodo ≈ 1,76 µs ≈ 568 kHz, que es el ritmo medido del controlador original (`firmware/src/codificacion.rs:5-17`, `firmware/docs/ALCANCE.md:35-38`).
- Trama por tira: 30 × 12 + 40 bytes de reset = 400 bytes, enviada en una sola transacción DMA (`firmware/src/codificacion.rs:8,20-22`; `firmware/src/leds.rs:21-25`), unos 1,4 ms por trama (`firmware/src/leds.rs:56`).
- El reordenamiento RGB → GRB se hace en `codificar` (`firmware/src/codificacion.rs:59-63`).
- La salida está tras el trait `SalidaLed { fn enviar(&mut self, tira, pixeles) }` (`firmware/src/leds.rs:17-19`).
- Se eligió SPI+DMA en lugar de RMT porque en el ESP32 clásico el RMT no tiene DMA y el Wi-Fi corrompía las tramas (`firmware/docs/ALCANCE.md:33-41`).

### 3.4 Límites de nivel aplicados por el motor

`escalar` aplica brillo global y desvanecido, y luego un tope: 0xA7 si r = g = b, 0xD5 en otro caso, reescalando los tres canales para conservar el tono (`firmware/src/efectos.rs:256-268`; constantes en `firmware/src/estado.rs:8,10`). Consecuencia para el diseño: un color `[255,255,255]` sale como `[0xA7,0xA7,0xA7]`, y ningún color configurado por un usuario llegará a 255 físico.

No existe el «límite de corriente configurable» que anuncia `firmware/docs/ALCANCE.md:111`: el único control de consumo son esos dos topes.

---

## 4. Arranque y modelo de concurrencia

### 4.1 Secuencia de arranque (`firmware/src/main.rs:25-59`)

1. Parches y logger (`:26-27`).
2. Periféricos, bucle de eventos del sistema y partición NVS por defecto (`:30-32`).
3. `Config::cargar` lee NVS; el `Estado` guardado pasa a ser el estado en vivo (`:35-36`).
4. LEDs y **hilo de efectos** — antes que la red, para que la luz responda enseguida (`:41-42`).
5. Hilo de guardado del estado en NVS (`:45`).
6. Wi-Fi; `wifi::iniciar` **bloquea hasta ~30 s** si hay SSID guardado (`:48`; `firmware/src/wifi.rs:149-150`).
7. Servidor HTTP (`:51`).
8. Marca la partición OTA como válida (`:54`).
9. Consola serie (`:59`) y bucle de informe de red cada 2 s (`:65-74`).

Consecuencia: el servidor HTTP no acepta conexiones hasta que el Wi-Fi termina su primer intento (hasta 30 s tras el arranque), aunque la luz ya esté encendida con el estado restaurado.

### 4.2 Hilos

Todos son `std::thread` (pthreads de ESP-IDF sobre FreeRTOS). No hay `async`, ni executor, ni `embassy`.

| Hilo | Pila | Núcleo / prioridad | Qué hace | Fuente |
|---|---|---|---|---|
| principal | 16 384 | por defecto | Arranque; luego informe de red cada 2 s | `firmware/sdkconfig.defaults:2`, `firmware/src/main.rs:65-74` |
| `efectos` | 8 192 | **núcleo 1, prioridad 10** | Bucle de 20 ms: copia el `Estado`, calcula el cuadro, envía las dos tiras | `firmware/src/main.rs:116-146` |
| `guardar_estado` | 6 144 | por defecto | Cada 250 ms compara el estado y lo escribe en NVS tras 2 s sin cambios | `firmware/src/config.rs:153-176` |
| `wifi` (supervisor) | 8 192 | por defecto | Dueño único del driver Wi-Fi; ciclo de 1 s; atiende comandos por canal | `firmware/src/wifi.rs:208-212`, `:516-533` |
| consola serie | 4 096 | por defecto | Lee líneas de stdin | `firmware/src/main.rs:94-112` |
| tarea del servidor HTTP | 10 240 | sin fijar a núcleo, prioridad 5 | Ejecuta todos los handlers | `firmware/src/web.rs:85`; **[dep]** `esp-idf-svc-0.54.2/src/http/server.rs:161,176` |
| `reinicio` | 3 072 | por defecto | Efímero: espera 500 ms y reinicia | `firmware/src/ota.rs:73-86` |

La configuración de hilo fijada para `efectos` se restablece a la de por defecto justo después (`firmware/src/main.rs:148-149`).

### 4.3 Estado compartido y sincronización

| Objeto | Tipo | Quién escribe | Quién lee |
|---|---|---|---|
| Estado de la luz | `EstadoCompartido = Arc<Mutex<Estado>>` (`firmware/src/estado.rs:75`) | Handlers HTTP, mediante `modificar` (`firmware/src/web.rs:367-371`) | Hilo `efectos` (`firmware/src/main.rs:130`), hilo `guardar_estado` (`firmware/src/config.rs:164`), `GET /api/estado` (`firmware/src/web.rs:133`) |
| Configuración y handle NVS | `ConfigCompartida = Arc<Mutex<Config>>` (`firmware/src/config.rs:39`) | `POST /api/wifi` (`firmware/src/web.rs:242`), hilo `guardar_estado` (`firmware/src/config.rs:165-167`) | `GET /api/wifi` (`firmware/src/web.rs:153`) |
| Foto del Wi-Fi | `Arc<Mutex<InfoWifi>>` (`firmware/src/wifi.rs:118`) | Supervisor, cada segundo (`firmware/src/wifi.rs:465-487`) | `Wifi::info()` desde HTTP y el hilo principal |
| Comandos al Wi-Fi | `mpsc::Sender<Comando>` (`firmware/src/wifi.rs:99-102`, `:119`) | Handlers HTTP | Supervisor (`firmware/src/wifi.rs:518`) |

Detalles relevantes:

- `bloquear()` ignora el envenenamiento del mutex (`firmware/src/config.rs:42-44`). El hilo de efectos, en cambio, usa `lock().map(...).unwrap_or_default()` (`firmware/src/main.rs:130`): con el mutex envenenado pintaría el `Estado` por defecto (blanco, brillo 128) en vez del real.
- El hilo `guardar_estado` mantiene tomado el mutex de `Config` mientras escribe en NVS (`firmware/src/config.rs:165-168`); `GET /api/wifi` y `POST /api/wifi` esperan ese mutex.
- No hay ningún mecanismo de notificación (ni `Condvar`, ni canal, ni contador de revisión) asociado al `Estado`: los consumidores lo sondean (20 ms el motor, 250 ms el guardado, 3 s la página web — `firmware/src/web/index.html:432`).

### 4.4 Cómo se escribe a los LED

1. Cada 20 ms (`PERIODO_CUADRO`, `firmware/src/main.rs:23`) el hilo `efectos` clona el `Estado` (`:130`).
2. `Motor::cuadro(&estado, t_ms)` devuelve `[[Rgb; 30]; 2]` (`firmware/src/efectos.rs:230-246`). Es lógica pura y determinista en función de (estado, tiempo), sin asignaciones de memoria (`firmware/src/efectos.rs:1-14`).
3. Para cada tira, `salida.enviar(tira, &cuadro[tira])` (`firmware/src/main.rs:133-137`).
4. Las dos tiras se reenvían en **todos** los cuadros, aunque el color sea fijo.
5. Si el bucle se atrasa, no acumula retraso (`firmware/src/main.rs:138-144`).

El motor añade por su cuenta un desvanecido lineal de 500 ms al encender y apagar (`firmware/src/efectos.rs:21`, `:171-217`). **No hay transición entre dos colores sólidos**: un cambio de color es instantáneo en el siguiente cuadro (`Efecto::Solido => px.fill(tira.color)`, `firmware/src/efectos.rs:273`).

### 4.5 Modelo de datos de la luz (`firmware/src/estado.rs`)

```rust
pub struct Estado { pub encendido: bool, pub brillo: u8, pub tiras: [EstadoTira; 2] }
pub struct EstadoTira { pub efecto: Efecto, pub color: [u8; 3], pub velocidad: u8 }
```

(`firmware/src/estado.rs:47-67`.) `Efecto` tiene 10 variantes serializadas en `snake_case`: `solido`, `arcoiris`, `marquee`, `color_water`, `sirena`, `ciclo`, `respirar`, `autoplay`, `color_energy`, `color_gradual` (`firmware/src/estado.rs:17-30`). Valor de fábrica: encendido, brillo 128, ambas tiras en sólido blanco a velocidad 50 (`firmware/src/estado.rs:55-73`).

El archivo se declara «CONTRATO: no cambiar sin coordinar» (`firmware/src/estado.rs:1`) y se comparte con las pruebas de host.

---

## 5. Servidor HTTP

### 5.1 Implementación y configuración

- Tipo: `esp_idf_svc::http::server::EspHttpServer` (`firmware/src/web.rs:17`, `:91`), envoltorio del componente `esp_http_server` de ESP-IDF.
- Configuración explícita (`firmware/src/web.rs:84-90`):

| Parámetro | Valor en el firmware | Valor por defecto del crate **[dep]** |
|---|---|---|
| `stack_size` | 10 240 | 6 144 sin HTTPS (`server.rs:139`) |
| `max_uri_handlers` | 24 (hay 16 registrados, `firmware/src/web.rs:83`) | 32 (`server.rs:143`) |
| `max_open_sockets` | **5** | 4 (`server.rs:142`) |
| `lru_purge_enable` | `true` | `true` (`server.rs:145`) |
| `http_port` | 80 (por defecto) | 80 (`server.rs:131`) |
| `ctrl_port` | 32768 (UDP interno) | `server.rs:132` |
| `max_resp_headers` | 8 | `server.rs:144` |
| `uri_match_wildcard` | `false`: cada ruta es exacta | `server.rs:146` |
| `keep_alive` (TCP) | ninguno | `server.rs:147` |
| `core` | sin fijar | `server.rs:134`, `:176` |

- Valores que el crate fija sin posibilidad de configurarlos **[dep]**: prioridad de tarea 5, `backlog_conn` 5, `recv_wait_timeout` 5 s, `send_wait_timeout` 5 s (`esp-idf-svc-0.54.2/src/http/server.rs:161,182,184-185`).
- Los campos `max_sessions` (16) y `session_timeout` (20 min) de `Configuration` **no se usan** en ninguna parte del crate 0.54.2 (solo aparecen en la definición y en el `Default`, `server.rs:111-112,135-136`): no son un límite real.
- Límites de ESP-IDF fijados en `firmware/sdkconfig.defaults:11-12`: cabeceras de petición hasta 1 024 bytes, URI hasta 512 bytes.
- Cuerpo JSON: máximo 2 048 bytes (`MAX_CUERPO`, `firmware/src/web.rs:31`), comprobado por `Content-Length` y de nuevo al leer (`firmware/src/web.rs:406-426`). Cada petición POST reserva un búfer de 2 049 bytes (`:412`).
- Sin TLS (`firmware/docs/API.md:10`). Sin cabeceras CORS. Las respuestas JSON llevan `Cache-Control: no-store` (`firmware/src/web.rs:466`).
- Las rutas inexistentes devuelven el 404 por defecto de ESP-IDF, que no es JSON (`firmware/docs/API.md:43`).

**[ESP-IDF] Pendiente de validación:** `esp_http_server` atiende todas las conexiones desde **una sola tarea**, de modo que los handlers se ejecutan de uno en uno. Con `lru_purge_enable`, cuando se alcanzan los 5 sockets y llega una conexión nueva, el servidor cierra la que lleva más tiempo sin actividad. `max_open_sockets` está acotado por `CONFIG_LWIP_MAX_SOCKETS` (10 por defecto) menos 3 sockets de uso interno. Estas tres afirmaciones proceden de la documentación de ESP-IDF, no de este repo.

Si lo anterior se confirma, dos handlers actuales bloquean el servidor entero:

- `GET /api/wifi/redes` espera al supervisor hasta 15 s (`firmware/src/wifi.rs:144`), y el supervisor puede estar ocupado hasta 30 s en una reconexión (`firmware/src/wifi.rs:46`, `:432`).
- `POST /api/ota` lee y escribe en flash hasta 1,875 MB dentro del handler (`firmware/src/ota.rs:142-176`).

### 5.2 WebSocket y streaming en las versiones fijadas

- **WebSocket [dep]:** `esp-idf-svc 0.54.2` incluye `http::server::ws` con `EspHttpServer::ws_handler`, `EspHttpWsConnection` y `EspHttpWsDetachedSender` (`esp-idf-svc-0.54.2/src/http/server.rs:1304-1305`, `:1359`, `:1648`). Todo el módulo está tras `#[cfg(esp_idf_httpd_ws_support)]` (`:1304`), que corresponde a `CONFIG_HTTPD_WS_SUPPORT=y` (`esp-idf-svc-0.54.2/src/ws.rs:7`). Esa opción **no** está en `firmware/sdkconfig.defaults`, por lo que hoy el módulo no se compila. No requiere ninguna feature de cargo adicional.
- **Envío desde otro hilo [dep]:** `EspHttpWsDetachedSender::send` encola el envío en la tarea del servidor con `httpd_queue_work` + `httpd_ws_send_frame_async` y **espera** el resultado con un `Condvar` (`esp-idf-svc-0.54.2/src/http/server.rs:1564-1582`, `:1586-1600`). Es decir, se puede notificar a un cliente desde un hilo propio, pero el envío se serializa por la tarea del servidor.
- **Cierre de sesión [dep]:** el crate registra un `close_fn` y avisa al handler WebSocket del cierre de sus sockets (`esp-idf-svc-0.54.2/src/http/server.rs:386`, `:695-699`, `:1758-1785`).
- **Streaming / SSE [dep]:** `EspHttpConnection::write` envía cada escritura con `httpd_resp_send_chunk` (`esp-idf-svc-0.54.2/src/http/server.rs:1119-1131`), o sea `Transfer-Encoding: chunked`; la respuesta termina cuando el handler retorna (`:1157-1169`). Un handler podría mantener abierta una respuesta `text/event-stream` y seguir escribiendo, pero mientras tanto no retorna. El crate **no expone** handlers asíncronos de ESP-IDF (no hay ninguna referencia a `httpd_req_async_handler_begin` en su código).
- El firmware actual no usa ni WebSocket ni SSE; la página web sondea `GET /api/estado` cada 3 s (`firmware/src/web/index.html:336`, `:432`). `firmware/docs/ALCANCE.md:104` dejó WebSocket «fuera de la versión 1».

La evaluación de coste por conexión y la elección del mecanismo corresponden a A6.

### 5.3 Autenticación actual

- Una única key en la constante `API_KEY` (`firmware/src/web.rs:42`).
- Todos los GET son públicos; todos los POST exigen la key en `X-API-Key` o en `Authorization: Bearer` (`firmware/src/web.rs:3-4`, `:377-393`). La comparación no tiene salida temprana (`:396-401`).
- El firmware **publica la key sin autenticación**: la incrusta en la página `GET /` (`firmware/src/web.rs:97`; `firmware/src/web/index.html:141`) y en la documentación `GET /api` y `GET /api.md` (`firmware/src/web.rs:109-110`). El propio `firmware/docs/API.md:30` lo reconoce: «cualquiera en la misma red puede verla».
- No hay usuarios, sesiones, tokens por cliente, emparejamiento ni límite de frecuencia de peticiones.

### 5.4 Formato de errores

`{"error": "mensaje"}` con 400, 401, 413 o 500 (`firmware/src/web.rs:9-10`, `:472-477`; `firmware/docs/API.md:34-41`). Los mensajes están en español. Los campos JSON de todo el API están en español y `snake_case`.

---

## 6. API actual, endpoint por endpoint

Rutas registradas en `firmware/src/web.rs:98-271`. «Luz» = cambia directamente lo que muestran los LED.

### 6.1 Lectura (GET, sin autenticación)

| Ruta | Respuesta | Fuente |
|---|---|---|
| `/` | Página HTML de control (25 KB) con la API key incrustada | `web.rs:98-106` |
| `/api` | Documentación en HTML (render de `docs/API.md`) | `web.rs:111-119` |
| `/api.md` | La misma documentación en Markdown | `web.rs:120-128` |
| `/api/estado` | `Estado` completo: `{"encendido":bool,"brillo":0-255,"tiras":[{"efecto","color":[r,g,b],"velocidad":0-100},{…}]}` | `web.rs:132-135`; `docs/API.md:51-59` |
| `/api/efectos` | Lista `[{"nombre","color":bool,"velocidad":bool}]` | `web.rs:138-140`, `:484-494` |
| `/api/info` | `{"version","ip","rssi","modo":"sta"\|"ap","ssid","ssid_ap","heap_libre","uptime_s","particion","particion_estado"}` | `web.rs:144-146`, `:496-512` |
| `/api/wifi` | `{"ssid","conectado","modo"}`; nunca la clave | `web.rs:151-159` |
| `/api/wifi/redes` | Escaneo: `[{"ssid","rssi","canal","segura"}]`. **Bloquea hasta ~15 s** y puede cortar a los clientes del AP | `web.rs:164-169`; `wifi.rs:137-146`, `:489-514` |

Ojo con el espacio de nombres: `GET /api` ya está ocupado por la documentación HTML, y todas las rutas cuelgan de `/api/…` **sin versión**.

### 6.2 Control de la luz (POST, con API key) — todos escriben en el `Estado` y devuelven el `Estado` completo

| Ruta | Cuerpo | Efecto exacto | Luz | Fuente |
|---|---|---|---|---|
| `/api/encender` | `{"encendido":bool}` | Cambia `encendido` (desvanecido de 500 ms) | **Sí** | `web.rs:172-174` |
| `/api/color` | `{"tira":0\|1\|"todas","rgb":[r,g,b],"brillo"?:0-255}` | Pone `solido` + color en las tiras indicadas; brillo global opcional; **fuerza `encendido = true`** | **Sí** | `web.rs:176-188` |
| `/api/efecto` | `{"tira":…,"nombre":Efecto,"velocidad"?:0-100,"color"?:[r,g,b]}` | Cambia efecto, y opcionalmente velocidad y color; **fuerza `encendido = true`**; 400 si velocidad > 100 | **Sí** | `web.rs:190-209` |
| `/api/brillo` | `{"brillo":0-255}` | Cambia el brillo global; no enciende | **Sí** | `web.rs:211-213` |
| `/api/oficina` | `{"estado":"libre"\|"en_junta"}` | Ambas tiras en `solido`: blanco si `libre`, rojo `[255,0,0]` si `en_junta`; brillo 255; `encendido = true`; 400 con otro valor | **Sí** | `web.rs:215-229` |

Los cinco pasan por `post_json` (autenticación → cuerpo ≤ 2 KB → JSON → cambio) (`firmware/src/web.rs:350-364`). No son condicionales ni llevan identificador de cliente o de revisión: gana el último que escribe.

`/api/oficina` es el precedente directo de la nueva funcionalidad, pero con semántica incompatible: es un valor global que cualquier poseedor de la key pisa, con colores fijos en el código. La página web lo usa en su pestaña principal y deduce el «estado de oficina» mirando si ambas tiras están en blanco o en rojo (`firmware/src/web/index.html:197-214`).

### 6.3 Administración (POST, con API key)

| Ruta | Cuerpo | Efecto | Fuente |
|---|---|---|---|
| `/api/wifi` | `{"ssid":≤32 bytes,"clave"?:8-63 o vacía}` | Guarda en NVS, responde `{"ok":true,"mensaje":"reconectando"}` y reconecta ~0,5 s después. SSID vacío = olvidar la red y quedar en AP | `web.rs:233-250`, `:338-346`; `config.rs:81-95` |
| `/api/ota` | Binario `.bin` de la app, con `Content-Length` | Escribe el slot inactivo, lo activa, responde `{"ok":true,"bytes":N,"reinicio_ms":500}` y reinicia. 400/413/500 en errores | `web.rs:253-258`; `ota.rs:91-140` |
| `/api/reiniciar` | sin cuerpo | `{"ok":true,"reinicio_ms":500}` y reinicia a los 500 ms | `web.rs:260-271` |

### 6.4 Clientes actuales del API

El único cliente en el repo es la página embebida `firmware/src/web/index.html`: control manual de color, animaciones, encendido, modo oficina, Wi-Fi, información y OTA (`:214-239`, `:327`, `:336-415`). Guarda preferencias de interfaz en `localStorage` (`:163-164`).

---

## 7. Red: Wi-Fi, AP de respaldo, mDNS

### 7.1 Credenciales y modos (`firmware/src/wifi.rs`)

- Las credenciales Wi-Fi **no están en el código**: se leen de NVS (`firmware/src/config.rs:52-53`) y se configuran por `POST /api/wifi`.
- Con SSID guardado: STA con límite de 30 s (`wifi.rs:46`, `:262-270`). Autenticación WPA2-Personal, o abierta si la clave está vacía; PMF opcional (`wifi.rs:251-256`).
- Sin SSID o si falla: modo mixto **AP+STA**. AP `Luz-XXXX` (últimos 2 bytes de la MAC del AP), WPA2 con una clave fija en el código, canal 1, máximo 4 clientes, IP 192.168.71.1/24 con DHCP (`wifi.rs:36-40`, `:161-170`, `:279-291`). La IP es el valor por defecto de `embedded-svc 0.29` **[dep]** (`embedded-svc-0.29.0/src/ipv4.rs:211-215`).
- Estando en AP, reintenta como STA cada 30 s con límite de 15 s, salvo que haya clientes conectados al AP (`wifi.rs:48-50`, `:446-460`). Cuando la STA conecta, el AP sigue 60 s y se apaga (`wifi.rs:54`, `:438-443`).
- En STA, si se pierde la conexión reintenta 30 s y, si falla, vuelve al AP (`wifi.rs:429-435`).
- El supervisor comprueba el enlace una vez por segundo (`wifi.rs:55`, `:518-531`). Durante un reintento, el supervisor queda ocupado y no atiende comandos.
- **No hay portal cautivo**: no existe servidor DNS ni redirección; en modo AP hay que abrir `http://192.168.71.1` a mano (`firmware/docs/API.md:11`).
- No hay IP estática ni configuración de hostname por el usuario.
- El driver Wi-Fi recibe también la partición NVS (`firmware/src/main.rs:48`; `wifi.rs:158`), así que ESP-IDF guarda ahí sus propios datos además del espacio `luz`.

### 7.2 mDNS (`firmware/src/wifi.rs:217-225`)

- Activo con la feature `mdns` (por defecto). Se inicia una vez, tras el primer arranque del Wi-Fi (`wifi.rs:198-204`); si falla, solo deja un aviso en el log.
- Hostname `luz` → `luz.local` (`wifi.rs:43`, `:220`). Nombre de instancia `Luz LED` (`:221`).
- Servicio anunciado: `_http._tcp`, puerto 80, TXT `path=/` (`:222`).
- **[dep]** `EspMdns` solo existe si el componente `espressif/mdns` está presente (`esp-idf-svc-0.54.2/src/lib.rs:88`), lo que garantiza `firmware/Cargo.toml:32-33`.

Para DNS-SD del proyecto nuevo: el tipo de servicio es genérico (`_http._tcp`), no hay TXT con identificador de dispositivo ni versión de protocolo, y el hostname es el mismo en todas las placas.

### 7.3 Tiempo

No hay SNTP, RTC ni zona horaria en el código. Las únicas fuentes de tiempo son `Instant` y `esp_timer_get_time` (uptime, `firmware/src/web.rs:499`). Cualquier expiración de sesión deberá basarse en tiempo monótono.

---

## 8. Persistencia

- **Único almacén: NVS**, partición por defecto, espacio de nombres `luz` (`firmware/src/config.rs:17`, `:50`). No hay SPIFFS, LittleFS ni FAT (ninguna partición de datos de ese tipo en `firmware/partitions.csv`).
- Claves (`firmware/src/config.rs:18-22`):

| Clave | Contenido |
|---|---|
| `wifi_ssid` | SSID de la red (cadena) |
| `wifi_pass` | Clave Wi-Fi **en texto plano** |
| `estado` | JSON de `Estado` (del orden de 150 bytes) |
| `admin_pass`, `admin_clave`, `api_keys` | Obsoletas: se **borran** en cada arranque (`config.rs:21`, `:54-60`) |

- Todo se guarda como cadenas con `set_str` (`config.rs:88-89`, `:104`) y se lee con `str_len` + `get_str` (`config.rs:111-118`).
- Un JSON de estado corrupto o incompatible se sustituye en silencio por `Estado::default()` (`config.rs:61-67`). **Implicación:** cambiar la forma de `Estado` (por ejemplo, añadir un campo sin `#[serde(default)]`) hace que tras la OTA se pierda el estado guardado; no hay versionado de esquema.
- **Estrategia de escritura:** el hilo `guardar_estado` escribe el `Estado` cuando lleva 2 s sin cambiar y difiere del último guardado (`config.rs:25-27`, `:139-150`, `:162-173`). `guardar_estado` no escribe si el valor es igual al guardado (`config.rs:99-102`). Si la escritura falla, reintenta a los 2 s (`config.rs:167-171`).
- **Esa persistencia es automática e incondicional**: cualquier cambio del `Estado`, venga de donde venga, termina en flash. Si el ESP32 pasa a decidir el color según las juntas, cada transición (tras 2 s de estabilidad) escribiría en NVS.
- **Restauración al arrancar:** el estado guardado se aplica de inmediato y la luz se enciende con él antes de que haya red (`firmware/src/main.rs:35-42`).

---

## 9. OTA y particiones

### 9.1 Tabla de particiones (`firmware/partitions.csv:2-6`)

| Nombre | Tipo | Offset | Tamaño |
|---|---|---|---|
| `nvs` | data/nvs | 0x9000 | 0x6000 (24 KB) |
| `otadata` | data/ota | 0xF000 | 0x2000 (8 KB) |
| `phy_init` | data/phy | 0x11000 | 0x1000 (4 KB) |
| `ota_0` | app | 0x20000 | 0x1E0000 (1 920 KB) |
| `ota_1` | app | 0x200000 | 0x1E0000 (1 920 KB) |

Aritmética sobre una flash de 4 MB (0x400000):

- `ota_1` termina en 0x3E0000 → quedan **0x20000 = 128 KB sin asignar** al final.
- Entre el final de `phy_init` (0x12000) y `ota_0` (0x20000) hay **0xE000 = 56 KB sin asignar**.
- No hay partición `factory`: la imagen flasheada por USB va a `ota_0`.

El tamaño real del binario de la app **no consta** en el repo (no hay artefactos). `firmware/docs/ALCANCE.md:28` estima entre 1,0 y 1,6 MB para un firmware de este tipo; el margen libre dentro del slot es, por tanto, desconocido.

El firmware incrusta en el binario `index.html` (25 173 bytes), `api.html` (5 670) y `docs/API.md` (12 152) (`firmware/src/web.rs:32-36`), y al arrancar crea en el **heap** tres copias procesadas que viven para siempre: la página con la key, el Markdown con la key y el HTML de la documentación (`firmware/src/web.rs:97`, `:109-110`). Son del orden de 55 KB de RAM permanentes (25 + 12 + ~18).

### 9.2 Flujo OTA (`firmware/src/ota.rs`)

- `POST /api/ota` exige `Content-Length`; rechaza 0 (400) y tamaños mayores que el slot (413) (`ota.rs:92-101`). La constante `TAMANO_SLOT` duplica a mano el valor de `partitions.csv` (`ota.rs:21-22`).
- Escribe en bloques de 4 096 bytes (`ota.rs:20`, `:147-157`), tolera 3 timeouts de socket consecutivos (`ota.rs:24`, `:163-168`), aborta si el cuerpo queda incompleto (`ota.rs:172-174`).
- `complete()` valida la imagen; después responde 200 y reinicia a los 500 ms (`ota.rs:125-139`).
- Una segunda OTA simultánea recibe 500 (`ota.rs:103-106`).
- **Rollback:** `CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y` (`firmware/sdkconfig.defaults:9`). La imagen nueva se marca válida cuando `wifi::iniciar` ha vuelto (en STA **o en AP**) y el servidor HTTP ha arrancado (`firmware/src/main.rs:48-56`; `ota.rs:29-34`). No hay un temporizador propio de 60 s: si el firmware no llega a ese punto, el rollback ocurre en el siguiente reinicio.
- No hay firma ni verificación de origen de la imagen más allá de la validación de formato de ESP-IDF y de la API key.
- **La OTA solo sustituye la app.** La tabla de particiones y el bootloader solo cambian flasheando por USB; por tanto, el tamaño de NVS (24 KB) es fijo para cualquier dispositivo actualizado por red.

---

## 10. Pruebas existentes

- `firmware/host-tests/tests/codificacion.rs`: 8 pruebas de la codificación SPI.
- `firmware/host-tests/tests/efectos.rs`: 21 pruebas del motor de efectos y de la (de)serialización de `Estado`.
- No hay pruebas de `web`, `wifi`, `config`, `ota` ni `leds` (dependen de ESP-IDF). La lógica pura `Debounce` de `config.rs:122-150` y `key_correcta`/`iguales` de `web.rs:386-401` no tienen pruebas porque viven en módulos que no compilan en el host.

### Resultado en esta máquina (macOS ARM, `rustc` estable, solo target `aarch64-apple-darwin`)

`firmware/host-tests/.cargo/config.toml:3` fija `target = "x86_64-unknown-linux-gnu"`.

| Comando (en `firmware/host-tests/`) | Resultado |
|---|---|
| `cargo test --locked` | **Falla**: `error[E0463]` (no encuentra `std` para `x86_64-unknown-linux-gnu`) al compilar `itoa` y `memchr`. |
| `CARGO_TARGET_DIR=<scratch> cargo test --locked --target aarch64-apple-darwin` | **Pasa**: `codificacion` 8 passed, `efectos` 21 passed, 0 failed. |

El directorio de salida se envió fuera del repo para no crear archivos en él.

---

## 11. Qué se puede reutilizar, qué hay que extender y qué estorba

### Reutilizable tal cual

| Pieza | Por qué |
|---|---|
| `codificacion.rs`, `leds.rs` | Driver de las tiras, aislado tras `SalidaLed`. El nuevo diseño no necesita tocarlo. |
| `efectos.rs` y el hilo `efectos` | Para mostrar un color basta escribir un `Estado` con `Efecto::Solido` en ambas tiras. Aporta el desvanecido de encendido/apagado y los topes de nivel. |
| `wifi.rs` | STA, AP de respaldo, reconexión, escaneo y mDNS ya resueltos. |
| `ota.rs` y la tabla de particiones | OTA con rollback operativa. |
| Ayudantes de `web.rs` | `post_json`, `leer_json`, `responder_json`, `responder_error`, `ErrorApi`, límite de cuerpo, comparación en tiempo constante. |
| `host-tests/` | Patrón establecido para probar lógica pura en el host: el núcleo de estado de usuarios puede seguirlo. |
| `GET /api/info`, `/api/wifi*`, `/api/ota`, `/api/reiniciar` | Administración del dispositivo, independiente del nuevo modelo. |

### Hay que extender

- **Modelo de estado:** hoy solo existe el `Estado` de la luz. Faltan usuarios, sesiones, estados personales, colores por usuario, configuración global, revisión y cálculo del estado general. Debería ser lógica pura (sin ESP-IDF) cuyo resultado se traduzca a un `Estado`.
- **Notificación de cambios:** no hay ningún mecanismo; todo es sondeo.
- **Persistencia:** añadir claves NVS para usuarios y configuración global, con política de escritura propia.
- **Autenticación:** de una key global a credenciales por cliente.
- **Servidor:** `max_open_sockets` (5), `max_uri_handlers` (24, 16 en uso) y, si se elige WebSocket, `CONFIG_HTTPD_WS_SUPPORT=y`.
- **mDNS:** tipo de servicio propio y TXT con identificador y versión, si se quiere distinguir varios dispositivos.
- **Versión del API:** las rutas actuales no llevan versión.
- **`host-tests/.cargo/config.toml`:** el target fijo impide ejecutar las pruebas en macOS sin `--target`.

### Estorba al nuevo diseño

1. **Los cinco endpoints de control directo** (§6.2) compiten con un color calculado por el ESP32. La página web embebida depende de ellos.
2. **`POST /api/oficina`** usa los mismos términos («libre», «en_junta») con otra semántica.
3. **La API key compartida y publicada** en `GET /`, `/api` y `/api.md` no sirve para distinguir usuarios ni para proteger la configuración global.
4. **La persistencia automática del `Estado`** (§8) convertiría los cambios de disponibilidad en escrituras de flash y restauraría tras un reinicio un color que afirma una disponibilidad que ya no se conoce.
5. **Handlers bloqueantes** en una tarea única (escaneo Wi-Fi, OTA) retrasarían heartbeats y eventos **[ESP-IDF, pendiente de validación]**.
6. **El arranque** no levanta HTTP hasta que el Wi-Fi termina su primer intento (hasta 30 s).
7. **`Estado` con dos tiras independientes y 10 efectos** es más de lo que el nuevo modelo necesita; hay que decidir cómo se proyecta «un color» sobre dos tiras y si los efectos siguen siendo accesibles.

---

## 12. Documentación desactualizada dentro del repo

| Documento | Dice | Realidad en el código |
|---|---|---|
| `firmware/docs/ALCANCE.md:5` | «Todavía no hay código» | El firmware está implementado (v0.3.0). |
| `firmware/docs/ALCANCE.md:102`, `firmware/docs/TAREA.md:117` | POST con HTTP Basic y contraseña de administrador | API key fija; las claves de administrador se borran de NVS (`config.rs:21`). |
| `firmware/docs/TAREA.md:114` | `POST /api/admin` | No existe en `web.rs`. |
| `firmware/docs/TAREA.md:57` | 7 efectos | 10 efectos (`estado.rs:19-30`). |
| `firmware/docs/ALCANCE.md:111` | Límite de corriente configurable | No implementado. |
| `firmware/docs/ALCANCE.md:112`, `firmware/docs/TAREA.md:122` | Rollback si no arranca en 60 s | No hay temporizador; ver §9.2. |
| `firmware/docs/API.md:145,320` | Versión `0.2.0` en los ejemplos | `Cargo.toml:3` dice `0.3.0`. |
| `docs/HALLAZGOS_LUZ_LED.md:19` | Nº de LEDs desconocido | 30 + 30 (`:21`, `:135`). |

`firmware/docs/API.md` coincide con `web.rs` en rutas, cuerpos y errores (se contrastaron las 16 rutas).

---

## 13. Secretos y credenciales en el repositorio

Se indica la ubicación, no el valor.

| Qué | Dónde | Observación |
|---|---|---|
| API key del firmware | `firmware/src/web.rs:42` (constante `API_KEY`) | Valor real versionado en git. En `firmware/docs/API.md` y `firmware/src/web/index.html:141` solo aparece el marcador `__API_KEY__`, que el firmware sustituye en ejecución. |
| Clave WPA2 del AP de configuración | `firmware/src/wifi.rs:37` (`AP_CLAVE`); repetida en `firmware/docs/API.md:11` y `firmware/docs/TAREA.md:99` | Clave por defecto fija, igual en todos los dispositivos; además se escribe en el log (`wifi.rs:287`). |
| Dirección MAC de la placa de desarrollo | `docs/HALLAZGOS_LUZ_LED.md:29` | Identificador de hardware, no una credencial. |

No se encontraron SSID ni claves de redes Wi-Fi reales, tokens ni certificados en el código, en `herramientas/` ni en las capturas. En el dispositivo, la clave Wi-Fi se guarda en NVS en texto plano (`config.rs:89`) y la flash no está cifrada (no hay opciones de cifrado en `sdkconfig.defaults`).

---

## 14. Contradicciones y fricciones con la especificación

1. **ESPEC §21** contempla que el firmware no esté en Rust. Ya lo está: no hay decisión de lenguaje pendiente.
2. **ESPEC §1 / bloque común** hablan de «una luz RGB». El hardware son dos tiras direccionables de 30 LEDs con efectos; el diseño debe definir cómo se muestra un único color (y si se usa la segunda tira para algo).
3. **ESPEC §9 y §3** (los clientes no envían colores operativos) frente a los cinco endpoints de §6.2 y la página web que los usa. **ESPEC §21** pide que no compitan con el mecanismo central.
4. **ESPEC §19** (un usuario no puede modificar el estado de otro) frente a una key única y pública.
5. **ESPEC §13** («no restaures sesiones antiguas») y **§9** («no presentes disponibilidad confirmada sin información») frente a la restauración del último `Estado` al arrancar.
6. **ESPEC §14** («evita escribir continuamente en flash») frente a la persistencia automática del `Estado` con debounce de 2 s.
7. **ESPEC §12** (eventos en lugar de sondeo) frente a un servidor sin WebSocket habilitado, con 5 sockets y sin mecanismo de notificación.
8. **ESPEC §11** (versión explícita del API) frente a rutas `/api/…` sin versión, con `GET /api` ocupado por la documentación.
9. **ESPEC §15** (varios dispositivos en la red) frente a un hostname mDNS fijo y un servicio genérico sin identificador.
10. **Colores de usuario:** los topes 0xD5/0xA7 y el tratamiento especial de r = g = b hacen que el color configurado no sea el emitido; conviene que el protocolo distinga color configurado y color mostrado, o lo documente.
11. **`TAREAS_SUBAGENTES.md:9`** dice que los hechos del repo «aún no se conocen»; este documento los fija.

---

## 15. Hechos no determinables desde el código

Pendientes de validación con hardware o con la toolchain del firmware:

1. **RAM libre real** (heap) en ejecución, en reposo y con N conexiones. Se puede leer con `GET /api/info` → `heap_libre` en una placa en marcha.
2. **Tamaño del binario** de la app y margen dentro del slot de 1 920 KB (requiere compilar).
3. **Tamaño físico de la flash y presencia de PSRAM** en la placa (`esptool flash-id`; el repo lo deja pendiente en `firmware/docs/ALCANCE.md:27`).
4. **Qué placa lleva la luz instalada** en la oficina: el repo solo describe la placa de desarrollo.
5. **Que el firmware compila hoy** con las versiones fijadas (no se pudo compilar aquí) y que la versión flasheada en el dispositivo corresponde a este commit.
6. **Comportamiento de `esp_http_server`** dado por conocido en §5.1: tarea única, purga LRU, techo de sockets por `CONFIG_LWIP_MAX_SOCKETS`. Valores por defecto de ESP-IDF v5.5.5 para todo lo que `sdkconfig.defaults` no fija (incluido `CONFIG_HTTPD_WS_SUPPORT` desactivado por defecto).
7. **Coste de RAM por conexión** HTTP o WebSocket y número máximo estable de clientes simultáneos.
8. **Capacidad útil de la partición NVS de 24 KB** una vez descontado lo que usa el driver Wi-Fi, y tamaño máximo por valor de cadena.
9. **Latencia real** entre un POST y el cambio visible en la luz (por diseño, hasta 20 ms de cuadro más la transmisión).
10. **Estabilidad de la señal de los LED** con más carga de red (más clientes, conexiones persistentes): el criterio «sin parpadeo» de `firmware/docs/TAREA.md:137` no tiene resultado registrado en el repo.
11. **Comportamiento de mDNS** con dos dispositivos con el mismo hostname y fiabilidad de `luz.local` en la red de la oficina y en cada sistema operativo.
12. **Consumo y fuente de alimentación** de la instalación real.
13. **Cómo se genera `dist/*.bin`** para la OTA (no documentado).
14. **Si la API key versionada es la que usa el dispositivo desplegado** y si hay otros clientes (scripts, atajos) que dependan de los endpoints actuales fuera de este repo.
