# Ingeniería inversa: luz LED RGB de 4 pines (V+ / KEY / SDATA / V-)

Documento técnico para que otro agente retome el trabajo sin repetir la investigación.
Estado al 2026-12-04: **protocolo identificado, decodificado y CONTROL CONFIRMADO**. La ESP32 (GPIO32 → BSS138 LV1→HV1 → SDATA, controlador original desconectado) controla la tira con Adafruit NeoPixel `NEO_GRB + NEO_KHZ800`: rojo → verde → azul salieron en el orden correcto, y el BSS138 aguantó los 800 kHz. Programa en `~/Arduino/control/` (copia en [herramientas/control.ino](../herramientas/control.ino)). **Actualización:** son 2 tiras de 30 LEDs. KEY resultó ser la línea de datos de la tira 2, y las dos se controlan de forma independiente con GPIO32 (tira 1) y GPIO33 (tira 2). Programa en [herramientas/dostiras.ino](../herramientas/dostiras.ino). Si se manda una cadena de 60 LEDs solo por SDATA, la tira 2 muestra basura de encendido: no está en cadena.

---

## 1. Resumen

| Dato | Valor |
|---|---|
| Protocolo en SDATA | **WS2812 / WS2811** (un hilo, codificado por ancho de pulso, 800 kHz nominal) |
| Bits por LED | 24 |
| Orden de color | **GRB** (byte 0 = verde, byte 1 = rojo, byte 2 = azul), MSB primero |
| Profundidad | 8 bits por canal (0x00–0xFF) |
| Fin de trama (reset) | línea en bajo > 50 µs (con un umbral de inactividad de 50 µs las tramas se alinean en el LED 0) |
| Alimentación de la luz | 5 V |
| Refresco | el controlador original retransmite continuamente, incluso con color fijo |
| Nº de LEDs | **desconocido**, > 14 (la captura RMT de 512 símbolos se llena antes de que acabe la trama) |
| KEY | **Es la línea de datos de la SEGUNDA tira** (también WS2812, GRB). Confirmado: al mandar NeoPixel por GPIO33 → LV2 → HV2 → KEY, la tira 2 se puso azul. El nombre "KEY" es engañoso. |
| Topología | **2 tiras de 30 LEDs, cada una con su propia línea de datos** (SDATA = tira 1, KEY = tira 2). NO están en cadena ni en paralelo: comparten solo V+ y V-. |

**Para controlar la luz desde un ESP32:** Adafruit NeoPixel `NEO_GRB + NEO_KHZ800` o FastLED `WS2812B, GRB` sobre GPIO 32, a través del convertidor de nivel (LV1 → HV1 → SDATA), **con el SDATA del controlador original desconectado**.

---

## 2. Hardware que funcionó

### 2.1 Placa lectora: LilyGO **T-PCIE v1.2** (ESP32-WROVER-E, MAC `cc:7b:5c:a6:10:d8`)
- USB-C con puente USB-serie **CH9102** (`1a86:55d4`) → `/dev/ttyACM0`. El reinicio automático por DTR/RTS funciona y esptool la programa sin tocar botones.
- FQBN usado: `esp32:esp32:esp32` (ESP32 Dev Module). No hace falta PSRAM.
- **La placa venía sin tiras de pines soldadas.** Un jumper metido en un orificio sin soldar NO hace contacto: con un jumper GPIO4→GND, el pin seguía leyendo 1. Hay que soldar los pines.
- **No usar GPIO 4** en esta placa: está cableado al PWRKEY del slot del módem PCIe. Evitar también 25/26/27 (módem), 12 (LED), 2/13/14/15 (tarjeta SD) y 16/17 (PSRAM del WROVER).
- **Pines usados:** GPIO **32** = SDATA, GPIO **33** = KEY. En el lado derecho de la placa están juntos 33, 32, GND y 3V3.

### 2.2 Convertidor de nivel bidireccional (tipo BSS138, 4 canales)
- HV = 5 V (V+ de la luz), LV = 3V3 de la ESP32, GND común en los dos lados.
- Lectura: SDATA → HV1 → LV1 → GPIO32; KEY → HV2 → LV2 → GPIO33.
- **El lado LV tiene resistencias pull-up de unos 10 kΩ a 3V3.** En reposo el GPIO lee 1, así que una prueba de "tocar el GPIO con 3V3" no produce ningún flanco. Para probar el contacto, toca el GPIO con **GND**.
- **Distorsión del BSS138:** los flancos de subida son lentos (los sube solo la resistencia pull-up). En la lectura aparecen **rebotes de unos 0.1 µs** a mitad de los pulsos altos, y los pulsos altos se miden un poco más cortos. Hay que filtrarlos por software (§4.2).
- Para **enviar** datos a la tira, ese mismo flanco lento puede ser marginal a 800 kHz. Si la tira falla o parpadea, usa un **74AHCT125 / 74HCT245**, o alimenta el primer LED a unos 4.3 V con un diodo en serie.

### 2.3 Conexión para leer (luz conectada a su controlador, la ESP32 escucha en paralelo)
```
Luz V+  ──── HV  (convertidor)        3V3 ESP32 ──── LV
Luz SDATA ── HV1 ── LV1 ───────────── GPIO32
Luz KEY ──── HV2 ── LV2 ───────────── GPIO33
Luz V-  ──── GND (los dos lados) ──── GND ESP32
ESP32 ── USB-C ── PC
```

### 2.4 Conexión para controlar (siguiente paso)
```
GPIO32 ── LV1 ── HV1 ── SDATA de la luz   (SDATA del controlador original DESCONECTADO)
Fuente de 5 V con corriente suficiente → V+ / V- de la luz, GND común con la ESP32
```

---

## 3. Mediciones (RMT a 10 MHz, 1 tick = 0.1 µs)

### 3.1 Histograma de la duración de los pulsos altos (después de juntar los rebotes)
```
tick(0.1us): 4:74472  5:8460  6:22720  8:5317  9:35800  10:5757  11:11687
```
- **Bit 0:** alto ≈ 0.4–0.5 µs. Grupo de 6 = bit 0 con un rebote fundido.
- **Bit 1:** alto ≈ 0.9–1.0 µs. Grupo de 11 = bit 1 con un rebote fundido.
- **Umbral de decisión: alto ≥ 8 ticks (0.8 µs) → 1.** Un primer intento con ≥ 6 daba basura porque clasificaba como 1 el grupo de 6 (bits 0 con rebote).
- En las capturas crudas se ve `alto 0.4 / bajo 1.1 µs` en los bits 0, es decir, un periodo medido de unos 1.5 µs. Puede estar alargado por la distorsión del convertidor; para transmitir se usa el temporizado estándar de 800 kHz de la librería.
- Actividad bruta: unos 33 000 flancos/s en SDATA con el efecto corriendo.

### 3.2 Evidencia del orden GRB (tramas con color fijo, primeros 4 LEDs)
| Color elegido en la app | Trama capturada |
|---|---|
| Rojo  | `00 FF 00  00 FF 00  00 FF 00 …` |
| Verde | `FF 00 00  FF 00 00  FF 00 00 …` |
| Azul  | `00 00 FF  00 00 FF  00 00 FF …` |

Otras observaciones:
- Arcoíris: `D4 00 00 | D4 15 00 | D4 2A 00 | D4 3F 00 …`. Un canal fijo en 0xD4 y otro que sube en pasos de 0x15. El patrón se desplaza entre tramas.
- Barrido o "cometa": un perfil de brillo `08 21 4B 88 D5 88 4B 21 08` que recorre la tira, cambiando de color (G, R, B, R+G, G+B, R+B).
- Blanco tenue: `3B 3B 3B`, `6B 6B 6B`, `A7 A7 A7`.
- **Blanco de la app** = `B3 B3 B3` (179 en los tres canales). No compensa el tono: G=R=B siempre.
- **Regulación de brillo del blanco** (dos barridos capturados): la app manda el **mismo valor en G, R y B** y lo baja de forma continua y fina: C7 → C1 → BA → B6 → AD → A6 → 99 → 8B → 7D → 6A → 5A → 4D → 40 → 36 → 2D → 25 → 1D → 16 → 0D → 07 → 04 → 01 → 00. **Máximo observado ≈ 0xC7 (199, unos 78%)**: la app parece limitar el brillo, probablemente para no pasarse de corriente. 0 = apagado.
- Hay tramas sueltas con valores absurdos (`FA`, `EE`, `D6`, una sola vez cada una): son **errores de bit** de la lectura a través del BSS138, más o menos 1 de cada 20 tramas. Filtra por mayoría o por repetición.
- **Por qué "blanco" se ve azul a bajo nivel:** con 255 × brillo 60/255 ≈ 60 por canal, el azul domina a la vista. La app usa 179 por canal. Para imitarla: `fill(Color(v,v,v))` con `setBrightness(255)` y v ≤ 199. A plena intensidad hacen falta unos 2.5 A para 60 LEDs: no se puede alimentar desde el USB.
- En los efectos, el brillo máximo es 0xD4–0xD5 (alrededor del 83%); con color fijo llega a 0xFF.
- Datos crudos: [herramientas/captura_colores_fijos.txt](../herramientas/captura_colores_fijos.txt). Contiene 4794 líneas `FRAME`; el rojo, el verde y el azul fijos están al final.

---

## 4. Método de lectura (para reproducirlo)

### 4.1 Toolchain
- `arduino-cli` 1.6.0 en `~/.local/bin`, core `esp32:esp32@4.0.0`. La API del RMT es la de Arduino-ESP32 3.x/4.x: `rmtInit`, `rmtRead`, `rmtSetRxMaxThreshold`, `rmt_data_t`.
- Compilar y subir:
  ```bash
  arduino-cli compile --fqbn esp32:esp32:esp32 --output-dir ~/Arduino/decoder/build ~/Arduino/decoder
  arduino-cli upload -p /dev/ttyACM0 --fqbn esp32:esp32:esp32 --input-dir ~/Arduino/decoder/build ~/Arduino/decoder
  ```
- El usuario ya está en el grupo `dialout`; los puertos se abren sin `sudo`.
- Arduino IDE 2.3.11 también está instalado en `~/Applications/` (se abre con `--no-sandbox` en Ubuntu 24.04).

### 4.2 Decodificador ([herramientas/decoder.ino](../herramientas/decoder.ino), también en `~/Arduino/decoder/`)
1. `rmtInit(32, RMT_RX_MODE, RMT_MEM_NUM_BLOCKS_8, 10000000)` → 512 símbolos como máximo y 0.1 µs por tick.
2. `rmtSetRxMaxThreshold(32, 500)` → 50 µs de inactividad = fin de trama. Así cada lectura empieza en el LED 0.
3. Se aplanan los símbolos a segmentos (nivel, duración). **Rebotes:** un segmento de ≤ 2 ticks se funde con el anterior y el siguiente. Después se unen los segmentos consecutivos del mismo nivel.
4. Cada pulso alto es un bit: `alto >= 8 ticks → 1`. Se empaquetan MSB primero.
5. Solo se imprime `FRAME bits=… bytes=… : XX XX …` cuando cambia, y un `HIST` cada 5 s.
- **Limitación:** con 512 símbolos y los rebotes caben unos 340–370 bits (≈ 14 LEDs). Para ver la trama completa, captura en bloques encadenados (RMT con DMA no está disponible en el ESP32 clásico) o usa un analizador lógico o la Pi Pico con sigrok (§7).

### 4.3 Captura desde la PC ([herramientas/captura.py](../herramientas/captura.py))
- `python3 herramientas/captura.py <segundos>` abre `/dev/ttyACM0` a 115200, **baja DTR y RTS**, da un pulso de RTS (reinicio) y lo suelta.
- **Trampa importante:** si se abre el puerto sin bajar DTR y RTS, el circuito de reinicio automático puede dejar la ESP32 detenida o reiniciada. En ese caso llegan unos 700 bytes de basura y luego nada, y parece que "no hay datos" cuando la placa ni siquiera está corriendo. Comprueba siempre que aparezca la línea `DECODER listo` o `Escuchando…`.
- **No dejes dos capturas abiertas a la vez** sobre el mismo puerto: se reparten los bytes. Para matarlas usa `pkill -f "^python3 -u -$"` o el PID; un `pkill -f` con un patrón que también aparezca en tu propio comando se mata a sí mismo.

---

## 5. Callejones sin salida (no repetir)

| Intento | Resultado | Causa |
|---|---|---|
| ESP32-CAM + CH343 o CH340 | Nunca entró a modo de programación (`boot:0x13`). La comunicación serie y la alimentación sí funcionaban. | El puente IO0→GND no hacía contacto. En algunas copias el "GND" junto a IO0 no es tierra. |
| ESP32 DevKit con CP2102 (`10c4:ea60`) | `Download mode detected, but getting no sync reply: TX path down`. Lo mismo con un USB-TTL externo en RX0/TX0. | RX0 (GPIO3) dañado o bloqueado en esa placa. Descartada. |
| sigrok desde apt (Ubuntu 24.04, libsigrok 0.5.2) | No trae el controlador `raspberrypi-pico`. | Se compiló desde git en `~/.local` (ver §7). |
| GPIO 4/5 en la T-PCIE | Cero flancos, incluso con un jumper a GND. | La placa no tenía pines soldados, y GPIO4 es el PWRKEY del módem. |
| Prueba de "tocar con 3V3" con el convertidor puesto | Sin flancos. | La resistencia pull-up del lado LV ya mantiene el pin en 1. Toca con GND. |
| Umbral de bit = 6 ticks | Bytes revueltos. | Los bits 0 con rebote miden 6 ticks. El umbral correcto es 8. |
| `apt` bloqueado por `unattended-upgrade` | Se quedó horas evaluando paquetes, sin ningún `dpkg` activo. | Se mató con `kill -9`; `dpkg --audit` quedó limpio. |

---

## 6. Pendiente / desconocido

0. **RESUELTO:** 30 + 30 LEDs; KEY = datos de la tira 2. Los puntos 1 y 2 quedan como referencia histórica.
1. **Número de LEDs.** Opciones: (a) un programa de control que encienda los LEDs de uno en uno y que el usuario los cuente; (b) contar los bits por trama con un capturador sin límite de 512 símbolos (Pico + sigrok, o el contador de flancos de `sniffer_2pines.ino` integrando los flancos entre huecos de reset).
2. **KEY (GPIO33).** Con el programa de interrupciones hubo unos 50 cambios durante los efectos (siempre leía 0 al consultar, lo que sugiere pulsos cortos), y 4 tramas RMT en otra captura. No se ha caracterizado. Hipótesis: botón de modo o línea de estado. Siguiente paso: capturar KEY sola, con su histograma, mientras se pulsan cosas en la app o en el control.
3. **Frecuencia de refresco** del controlador original (no medida).
4. **Comprobar la transmisión** a través del BSS138 a 800 kHz (§2.2).

## 7. Herramientas disponibles en la máquina

- `~/.local/bin/arduino-cli`, `~/.local/bin/esptool`, `pio`.
- sigrok compilado desde git: libsigrok (solo el controlador `raspberrypi-pico`), libsigrokdecode y sigrok-cli 0.8.0-git en `~/.local`. **Necesita `LD_LIBRARY_PATH=$HOME/.local/lib`.** Trae el decodificador `rgb_led_ws281x`.
- Firmware sigrok-pico ya descargado: `sigrok-src/sigrok-pico/pico_sdk_sigrok/release/pico_baseline.uf2` (D2 = GP2, D3 = GP3; los canales deben habilitarse contiguos desde D2). La Pico todavía no se ha usado.
- Sketches: `~/Arduino/decoder/` (decodificador GRB), `~/Arduino/sniffer/` (RMT + contador de flancos en 32/33), `~/Arduino/pintest/` (lectura de niveles de pines). Hay copias en [herramientas/](../herramientas/).

## 8. Esqueleto del programa de control (probado: funciona, colores correctos)
```cpp
#include <Adafruit_NeoPixel.h>
#define PIN 32
#define N   60          // ajustar cuando se sepa el número real de LEDs
Adafruit_NeoPixel tira(N, PIN, NEO_GRB + NEO_KHZ800);
void setup() { tira.begin(); tira.setBrightness(80); }
void loop() {
  tira.fill(tira.Color(255, 0, 0)); tira.show(); delay(1000);   // rojo
  tira.fill(tira.Color(0, 255, 0)); tira.show(); delay(1000);   // verde
  tira.fill(tira.Color(0, 0, 255)); tira.show(); delay(1000);   // azul
}
```
Ojo: `Color(r, g, b)` recibe RGB y la librería lo reordena a GRB por la bandera `NEO_GRB`. Si los colores salen cambiados, la bandera está mal, no los valores.
