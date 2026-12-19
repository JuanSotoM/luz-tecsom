# API de luz-esp32

API HTTP + JSON del firmware de la luz LED (2 tiras WS2812 de 30 LEDs). La luz muestra el estado de la oficina, que calcula el propio equipo a partir de lo que reportan las aplicaciones de escritorio: ese protocolo (`/api/v1/…`, WebSocket) está descrito en `docs/protocolo.md` del repositorio y resumido [abajo](#api-v1). El resto de rutas son de administración y de control manual. Este archivo es la única fuente de la documentación: el firmware lo incrusta al compilar y lo muestra en **`GET /api`** (y en crudo en `GET /api.md`). Si cambias una ruta en `src/web.rs`, actualiza este archivo; al recompilar, la placa sirve la versión nueva.

## Conexión

| | |
|---|---|
| **URL base** | `http://luz.local` (mDNS) o la IP de la placa (sale por serial y en `GET /api/info`) |
| **Puerto** | 80, HTTP sin TLS |
| **Modo AP** | Sin red configurada, o si no conecta en 30 s, la placa crea la red `Luz-XXXX` (clave `luz12345`, canal 1). Ahí la URL base es `http://192.168.71.1`. Cada 30 s reintenta conectarse a la red guardada. |
| **Formato** | Peticiones y respuestas en JSON (`Content-Type: application/json`), salvo `GET /`, `GET /api` y `POST /api/ota` |

## Autenticación

El equipo tiene **una clave propia**, que no está en el firmware ni en el repositorio. La define la primera persona que se registra con la aplicación o que entra a la página web; a partir de ahí hay que conocerla.

- Son públicas: `GET /`, `/api`, `/api.md`, `/api/v1/info`, `/api/estado`, `/api/efectos`, `/api/info` y `/api/wifi`.
- **Las demás rutas** exigen la clave en una de estas cabeceras:
  - `X-API-Key: <clave>`
  - `Authorization: Bearer <clave>`
- Tras 5 claves incorrectas distintas, el equipo rechaza todas durante un minuto (`429`). Repetir la misma cuenta una sola vez.
- Para cambiarla: `POST /api/v1/clave` con `{"actual": "…", "nueva": "…"}`.
- Si se pierde: conectar el equipo por USB, abrir el puerto serie (115200) y escribir `borrar-clave` + Enter. Los usuarios se conservan.
- El tráfico va sin cifrar (HTTP): alguien que capture la red local puede ver la clave. No expongas el equipo a internet.

## Errores

Todos los errores responden `{"codigo": "…", "error": "mensaje"}`:

| HTTP | `codigo` | Cuándo |
|---|---|---|
| `400` | `invalido` | Falta el cuerpo, JSON inválido, valor fuera de rango o cuerpo de más de 2048 bytes |
| `401` | `no_autorizado`, `clave_incorrecta` | Falta la clave o no es correcta |
| `403` | `sin_reclamar` | El equipo todavía no tiene clave |
| `404` | `no_existe` | No existe ese usuario |
| `409` | `modo_automatico` | Control manual sin activar antes el modo manual |
| `409` | `id_en_uso`, `ya_reclamado` | Ver `docs/protocolo.md` |
| `413` | — | En `/api/ota`: la imagen no cabe en la partición (0x1E0000 bytes) |
| `429` | `bloqueado` | Demasiadas claves incorrectas seguidas |
| `500` | `interno` | Error interno (escaneo Wi-Fi, flash, OTA) |
| `503` | `registro_lleno` | Ya hay 16 usuarios |

Las rutas que no existen responden `404` con el texto por defecto del servidor de ESP-IDF (no JSON).

## API v1

| Método | Ruta | Auth | Descripción |
|---|---|---|---|
| GET | `/api/v1/info` | — | Identidad, versiones, límites, memoria y tiempo encendido. Sirve para comprobar que el equipo responde |
| GET | `/api/v1/instantanea` | clave o usuario | Usuarios, estados, colores globales, estado general y color de la luz |
| POST | `/api/v1/usuarios` | clave en el cuerpo | Registra un equipo |
| DELETE | `/api/v1/usuarios/<id>` | clave | Elimina un usuario |
| POST | `/api/v1/clave` | — / clave actual | Define o cambia la clave |
| POST | `/api/v1/manual` | clave | `{"minutos": 0–60}`: activa el modo manual; 0 vuelve al automático |
| WS | `/api/v1/ws` | token de usuario | Sesión de la aplicación: estado, heartbeats, cambios y eventos |

### Modo manual

`encender`, `color`, `efecto` y `oficina` solo funcionan en modo manual; si no, responden `409` y la luz no cambia. El modo manual caduca solo (60 minutos como máximo) y las aplicaciones avisan de que está activo. El estado de la oficina se sigue calculando y se muestra en cuanto termina.

## Modelo de datos

### Estado

Lo que muestran las tiras en este momento. Lo devuelve `GET /api/estado` y **todas las rutas POST de control** (`encender`, `color`, `efecto`, `brillo`, `oficina`) tras aplicar el cambio.

```json
{
  "encendido": true,
  "brillo": 128,
  "tiras": [
    { "efecto": "solido", "color": [255, 255, 255], "velocidad": 50 },
    { "efecto": "arcoiris", "color": [255, 0, 0], "velocidad": 70 }
  ]
}
```

| Campo | Tipo | Descripción |
|---|---|---|
| `encendido` | bool | Al encender o apagar hay un desvanecido de 500 ms |
| `brillo` | 0–255 | Brillo global, se aplica a las dos tiras |
| `tiras` | arreglo de 2 | Índice 0 = tira 1 (GPIO32), índice 1 = tira 2 (GPIO33) |
| `tiras[].efecto` | string | Uno de los [efectos](#efectos) |
| `tiras[].color` | `[r, g, b]`, 0–255 | Color base; solo lo usan algunos efectos |
| `tiras[].velocidad` | 0–100 | 50 = velocidad nominal de la app original |

- Este estado no se guarda: al arrancar, la luz está apagada hasta que se conecta la primera aplicación.
- Los niveles reales se limitan como en la app original: máximo `0xD5` por canal en colores y `0xA7` en blanco (r = g = b). Por eso `[255,255,255]` no da el máximo físico.

### Tira

El campo `tira` de las peticiones acepta:

| Valor | Significado |
|---|---|
| `0` | Tira 1 |
| `1` | Tira 2 |
| `"todas"` | Las dos |

### Efectos

| `nombre` | Usa `color` | Usa `velocidad` | Comportamiento (a velocidad 50) |
|---|---|---|---|
| `solido` | sí | no | Toda la tira de un color |
| `arcoiris` | no | sí | Arcoíris HSV a lo largo de la tira; una vuelta de tono cada 10 s |
| `marquee` | sí | sí | LEDs alternos encendidos; avanza un paso cada 100 ms |
| `color_water` | no | sí | Bloques de 10 LEDs (rojo, blanco, magenta, cian, amarillo, azul, verde) que avanzan 1 LED cada 15.6 ms |
| `sirena` | no | sí | Mitad roja / mitad azul con destellos y luego 3 destellos blancos; ciclo de 1.24 s. La tira 2 va en espejo |
| `ciclo` | no | sí | Rojo, verde, azul y blanco 5 s cada uno, el blanco se desvanece en 5 s y repite |
| `respirar` | sí | sí | El color sube y baja suavemente; periodo de 8 s (vel. 0) a 2 s (vel. 100) |
| `autoplay` | no | sí | Arcoíris que recorre la tira rápido (vuelta de tono cada 860 ms) |
| `color_energy` | no | sí | Salta de color cada 730 ms (cian, rojo, amarillo, blanco, azul, magenta, verde) |
| `color_gradual` | no | sí | Pulsos que suben y bajan de 2.47 s, cambiando de color en cada pulso |

**Velocidad:** multiplica los tiempos de arriba por 4× (velocidad 0, más lento) → 1× (50) → 0.5× (100, más rápido), lineal por tramos. `respirar` usa su propia escala (ver tabla). Al cambiar la velocidad el efecto sigue sin saltos.

`GET /api/efectos` devuelve esta misma lista con las columnas `color` y `velocidad`.

## Rutas

| Método | Ruta | Auth | Descripción |
|---|---|---|---|
| GET | `/` | — | Página web de control |
| GET | `/api` | — | Esta documentación (HTML) |
| GET | `/api.md` | — | Esta documentación en Markdown |
| GET | `/api/estado` | — | Estado actual |
| GET | `/api/efectos` | — | Efectos disponibles |
| GET | `/api/info` | — | Versión, red, memoria, partición OTA |
| GET | `/api/wifi` | — | Red configurada y estado de conexión |
| GET | `/api/wifi/redes` | clave | Escanea redes Wi-Fi visibles |
| POST | `/api/encender` | clave, modo manual | Enciende o apaga |
| POST | `/api/color` | clave, modo manual | Color sólido en una o ambas tiras |
| POST | `/api/efecto` | clave, modo manual | Efecto en una o ambas tiras |
| POST | `/api/brillo` | clave | Brillo global, también en modo automático (se guarda) |
| POST | `/api/oficina` | clave, modo manual | Atajo: blanco (libre) o rojo (en junta) |
| POST | `/api/wifi` | clave | Guarda la red Wi-Fi y reconecta |
| POST | `/api/ota` | clave | Sube un firmware nuevo |
| POST | `/api/reiniciar` | clave | Reinicia la placa |

---

### GET /api/estado

Devuelve el [Estado](#estado).

### GET /api/efectos

```json
[
  { "nombre": "solido", "color": true, "velocidad": false },
  { "nombre": "arcoiris", "color": false, "velocidad": true }
]
```

(Una entrada por cada efecto, en el orden de la tabla de [efectos](#efectos).)

### GET /api/info

```json
{
  "version": "0.4.0",
  "ip": "192.168.1.40",
  "rssi": -58,
  "modo": "sta",
  "ssid": "MiRed",
  "ssid_ap": "Luz-3F2A",
  "heap_libre": 151234,
  "uptime_s": 3600,
  "particion": "ota_0",
  "particion_estado": "valida"
}
```

| Campo | Descripción |
|---|---|
| `version` | Versión del firmware (`Cargo.toml`) |
| `ip` | IP actual (`null` si aún no tiene) |
| `rssi` | Señal en dBm, más cerca de 0 = mejor |
| `modo` | `"sta"` (conectada a una red) o `"ap"` (red propia `Luz-XXXX`) |
| `ssid` / `ssid_ap` | Red a la que está conectada / nombre de su red de configuración |
| `heap_libre` | Memoria libre en bytes |
| `uptime_s` | Segundos desde el arranque |
| `particion` | Partición en ejecución (`ota_0` u `ota_1`) |
| `particion_estado` | `valida`, `pendiente` (todavía puede hacer rollback), `invalida`, `fabrica` o `desconocido` |

### GET /api/wifi

```json
{ "ssid": "MiRed", "conectado": true, "modo": "sta" }
```

Nunca devuelve la clave.

### GET /api/wifi/redes

Escanea las redes visibles. Tarda hasta ~10 s; en modo AP puede cortar un instante a los clientes conectados a `Luz-XXXX`.

```json
[
  { "ssid": "MiRed", "rssi": -52, "canal": 6, "segura": true },
  { "ssid": "Invitados", "rssi": -71, "canal": 11, "segura": false }
]
```

Una entrada por SSID (la de mejor señal), ordenadas de mejor a peor señal; omite las redes ocultas. `segura: false` = red abierta. Si el escaneo falla: `500`.

---

### POST /api/encender

```json
{ "encendido": false }
```

Responde el [Estado](#estado).

### POST /api/color

Pone el efecto `solido` con ese color en la(s) tira(s) indicada(s) y **enciende la luz**.

| Campo | Requerido | Tipo |
|---|---|---|
| `tira` | sí | [Tira](#tira) |
| `rgb` | sí | `[r, g, b]`, 0–255 |
| `brillo` | no | 0–255, cambia el brillo global |

```json
{ "tira": "todas", "rgb": [255, 0, 0], "brillo": 200 }
```

Responde el [Estado](#estado).

### POST /api/efecto

Aplica un efecto a la(s) tira(s) indicada(s) y **enciende la luz**.

| Campo | Requerido | Tipo |
|---|---|---|
| `tira` | sí | [Tira](#tira) |
| `nombre` | sí | Uno de los [efectos](#efectos) |
| `velocidad` | no | 0–100; si se omite, la tira conserva la que tenía |
| `color` | no | `[r, g, b]`; si se omite, la tira conserva el que tenía. Se guarda aunque el efecto no lo use |

```json
{ "tira": 0, "nombre": "respirar", "velocidad": 30, "color": [0, 120, 255] }
```

Responde el [Estado](#estado). Un `nombre` desconocido da `400`.

### POST /api/brillo

```json
{ "brillo": 64 }
```

Cambia solo el brillo global (no enciende la luz si está apagada). Se guarda en la flash y se aplica también en modo automático. Responde el [Estado](#estado).

### POST /api/oficina

Atajo heredado, solo en modo manual: no cambia el estado de nadie. Pone **las dos tiras** en sólido, brillo 255, y enciende.

| `estado` | Color |
|---|---|
| `"libre"` | Blanco |
| `"en_junta"` | Rojo |

```json
{ "estado": "en_junta" }
```

Responde el [Estado](#estado). Cualquier otro valor da `400`.

### POST /api/wifi

Guarda la red en la flash y reconecta.

| Campo | Requerido | Descripción |
|---|---|---|
| `ssid` | sí | Máx. 32 bytes. **Vacío (`""`) olvida la red** y deja la placa en modo AP |
| `clave` | no | 8–63 caracteres, o vacía/omitida para red abierta |

```json
{ "ssid": "MiRed", "clave": "secreta123" }
```

Respuesta: `{"ok": true, "mensaje": "reconectando"}`. La reconexión empieza ~0.5 s después de responder; si estabas conectado por la red anterior perderás la conexión y tendrás que buscar la placa en la nueva red (o en `Luz-XXXX` si no logra conectar).

### POST /api/ota

Sube un firmware nuevo. El cuerpo es el **`.bin` de la app en crudo** (no la imagen de flash completa), con `Content-Length` obligatorio. No aplica el límite de 2 KB.

- Escribe la partición OTA que no está en uso, la activa y **reinicia a los 500 ms**.
- Respuesta: `{"ok": true, "bytes": 1234567, "reinicio_ms": 500}`.
- Errores: `400` sin `Content-Length` o cuerpo vacío; `413` si no cabe en la partición; `500` si ya hay una actualización en curso, falla la escritura o la imagen es inválida.
- Rollback: el firmware nuevo se marca como válido solo cuando levanta Wi-Fi y HTTP. Si no lo logra, el bootloader vuelve a la versión anterior en el siguiente reinicio. Revisa `particion` y `particion_estado` en `GET /api/info`.

### POST /api/reiniciar

Sin cuerpo. Respuesta: `{"ok": true, "reinicio_ms": 500}` y la placa reinicia medio segundo después.

## Ejemplos con curl

```bash
KEY='la clave del equipo'
H='Content-Type: application/json'

# leer estado e info
curl http://luz.local/api/estado
curl http://luz.local/api/info

# estado de la oficina
curl -H "X-API-Key: $KEY" http://luz.local/api/v1/instantanea

# activar el modo manual 10 minutos (necesario para color, efecto, encender y oficina)
curl -H "X-API-Key: $KEY" -d '{"minutos":10}' http://luz.local/api/v1/manual

# las dos tiras en rojo
curl -H "X-API-Key: $KEY" -H "$H" -d '{"tira":"todas","rgb":[255,0,0]}' http://luz.local/api/color

# tira 1 roja, tira 2 azul
curl -H "X-API-Key: $KEY" -H "$H" -d '{"tira":0,"rgb":[255,0,0]}' http://luz.local/api/color
curl -H "X-API-Key: $KEY" -H "$H" -d '{"tira":1,"rgb":[0,0,255]}' http://luz.local/api/color

# modo oficina
curl -H "X-API-Key: $KEY" -H "$H" -d '{"estado":"en_junta"}' http://luz.local/api/oficina
curl -H "X-API-Key: $KEY" -H "$H" -d '{"estado":"libre"}' http://luz.local/api/oficina

# efecto
curl -H "X-API-Key: $KEY" -H "$H" -d '{"tira":"todas","nombre":"arcoiris","velocidad":50}' http://luz.local/api/efecto

# brillo y apagar
curl -H "X-API-Key: $KEY" -H "$H" -d '{"brillo":64}' http://luz.local/api/brillo
curl -H "X-API-Key: $KEY" -H "$H" -d '{"encendido":false}' http://luz.local/api/encender

# con Authorization: Bearer en lugar de X-API-Key
curl -H "Authorization: Bearer $KEY" -H "$H" -d '{"encendido":true}' http://luz.local/api/encender

# cambiar de red Wi-Fi
curl -H "X-API-Key: $KEY" -H "$H" -d '{"ssid":"MiRed","clave":"secreta123"}' http://luz.local/api/wifi

# OTA desde la terminal
curl -H "X-API-Key: $KEY" --data-binary @dist/luz-esp32-0.4.0.bin http://luz.local/api/ota

# reiniciar
curl -H "X-API-Key: $KEY" -X POST http://luz.local/api/reiniciar
```
