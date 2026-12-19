# Protocolo entre la aplicación y el ESP32 (versión 1)

Los tipos están en [`nucleo/src/protocolo.rs`](../nucleo/src/protocolo.rs) y los comparten el firmware, la aplicación y el simulador: si este documento y el código difieren, manda el código.

La conexión la abre siempre la aplicación. HTTP se usa para identificar el dispositivo y registrarse; todo lo demás va por **un único WebSocket** por cliente.

## Datos

| Tipo | Forma |
|---|---|
| Color | `"#RRGGBB"`, exactamente 6 dígitos hexadecimales |
| Identificador de usuario | UUID en minúsculas, generado por la aplicación al instalarse |
| Token | 128 bits aleatorios en hexadecimal (32 caracteres), generado por la aplicación |
| Nombre | 1 a 24 caracteres, sin caracteres de control. Puede repetirse |
| Disponibilidad (la reporta el cliente) | `libre`, `en_junta`, `desconocido` |
| Estado de usuario (lo publica el servidor) | los anteriores y `desconectado` |

**Estado general** — `{"estado", "en_junta", "color", "manual"}`. `estado` es `sin_usuarios`, `desconocido`, `libre`, `individual` o `multiple`. `color` es el que debe mostrar la luz, o `null` si no hay disponibilidad que mostrar. `manual: true` indica que la luz física está en modo de diagnóstico. Las reglas están en [reglas-estado.md](reglas-estado.md).

## HTTP

### `GET /api/v1/info` (pública)

```json
{"producto":"luzly","id":"Luz-3F2A","protocolo":1,"firmware":"0.4.0","reclamado":true,
 "usuarios":4,"conexiones":3,"max_usuarios":16,"max_conexiones":10,
 "uptime_s":3600,"memoria_libre":150000,"memoria_minima":120000}
```

La aplicación la consulta antes de cada conexión: comprueba que `id` sea el dispositivo elegido (para no entregar el token a otro equipo que haya heredado la IP) y que `protocolo` coincida. Los valores de memoria del ejemplo son ilustrativos.

### `POST /api/v1/usuarios`

```json
{"protocolo":1,"id":"<uuid>","token":"<32 hex>","nombre":"Salvador","color":"#0000FF","clave":"<clave del dispositivo>"}
```

- Responde `{"ok":true}`. **Es idempotente**: con el mismo `id` y `token` actualiza nombre y color; perder la respuesta y repetir no duplica al usuario.
- Si el dispositivo no tiene clave (`reclamado: false`), la enviada pasa a ser la suya (8 a 64 caracteres).
- Un `id` ya registrado con otro token da `409 id_en_uso`: conocer la clave no permite quedarse con la identidad de otra persona.

### Otras rutas

`GET /api/v1/instantanea` (con la clave, o con `Authorization: Bearer <id>:<token>`), `DELETE /api/v1/usuarios/<id>`, `POST /api/v1/clave` y `POST /api/v1/manual` están en [firmware/docs/API.md](../firmware/docs/API.md), junto con los códigos de error.

Equivalencia con las consultas que pide la especificación: la instantánea contiene los usuarios registrados, los conectados (`estado` ≠ `desconectado`), los estados individuales, la configuración global, el estado general y el color de la luz. Es una sola respuesta de 2.6 KB como máximo, medida con 16 usuarios y nombres de la longitud máxima.

## WebSocket `/api/v1/ws`

Tramas de texto sin fragmentar, un objeto JSON por trama, con el tipo en `t`. Cualquier otra trama de datos cierra la conexión. Máximo 512 bytes por mensaje del cliente.

### Del cliente

| `t` | Campos | Efecto |
|---|---|---|
| `hola` | `protocolo`, `id`, `token`, `estado` | Primer mensaje obligatorio, antes de 5 s |
| `estado` | `estado` | Reporta la disponibilidad actual. Se envía al cambiar y cada 10 s: **es el heartbeat** |
| `perfil` | `n`, `nombre?`, `color?` | Cambia los datos propios |
| `global` | `n`, `version`, `libre?`, `multiple?` | Cambia colores globales |
| `sincronizar` | — | Pide una instantánea |
| `adios` | — | Cierra la sesión: desconectado de inmediato |

No hay ningún mensaje para fijar el color de la luz ni para actuar en nombre de otro usuario: la identidad es la de la sesión.

### Del servidor

| `t` | Campos | Cuándo |
|---|---|---|
| `instantanea` | `protocolo`, `arranque`, `rev`, `usuarios`, `global`, `general` | Respuesta a `hola` y a `sincronizar` |
| `cambio` | `rev` y solo lo que cambió: `usuario?`, `eliminado?`, `global?`, `general?` | A todos, en cada cambio |
| `latido` | `rev` | Respuesta a cada `estado` |
| `ok` | `n` | Se aplicó el cambio `n` |
| `error` | `n?`, `codigo`, `error` | Con `n`: se rechazó ese cambio. Sin `n`: la sesión termina |

### Ejemplo

```mermaid
sequenceDiagram
    participant S as App de Salvador
    participant E as ESP32
    participant G as App de Gerardo
    S->>E: GET /api/v1/info
    E-->>S: id, protocolo
    S->>E: hola (id, token, libre)
    E-->>S: instantanea rev=41
    E-->>S: cambio rev=42 {usuario: Salvador libre, general: libre}
    E-->>G: cambio rev=42
    Note over S: abre la cámara (3 s)
    S->>E: estado en_junta
    Note over E: luz azul
    E-->>S: cambio rev=43 {usuario, general: individual #0000FF}
    E-->>G: cambio rev=43
    E-->>S: latido rev=43
    loop cada 10 s
        S->>E: estado en_junta
        E-->>S: latido rev=43
    end
```

### Revisiones

`rev` aumenta en 1 con cada cambio visible y solo con ellos. El cliente aplica un `cambio` si es exactamente `rev + 1`, ignora los repetidos o anteriores y, si hay un hueco, envía `sincronizar`. Como `latido` también trae `rev`, perder el último evento se nota en 10 s como mucho. El contador puede dar la vuelta.

### Modificaciones simultáneas

`global.version` aumenta con cada cambio de los colores globales. Quien modifica envía la versión que tenía a la vista; si ya no es la actual recibe `conflicto`, no se cambia nada, y la aplicación muestra el valor vigente. Pedir un valor que ya está puesto siempre responde `ok`.

### Sesiones

- Sin mensajes durante **30 s**, el usuario pasa a `desconectado`, se recalcula el estado general y se avisa a los demás.
- Si el socket se cierra sin `adios`, el usuario **conserva su estado** hasta esos 30 s, para que un corte breve no haga parpadear la luz.
- Hay una sesión por usuario: una nueva reemplaza a la anterior, que recibe `sesion_reemplazada`.
- Tras un reinicio del ESP32 nadie consta como conectado; cada cliente vuelve a reportar su estado actual.

### Límites

| Límite | Valor | Al excederlo |
|---|---|---|
| Usuarios registrados | 16 | `registro_lleno`; se eliminan desde la página del dispositivo |
| Clientes conectados | 10, contados al identificarse: quien reconecta ocupa su propio lugar | `demasiadas_conexiones`; el cliente reintenta cada minuto |
| Conexiones sin identificar | 2 a la vez, 5 s cada una | `demasiadas_conexiones` y cierre |
| Mensaje del cliente | 512 bytes | `invalido` y cierre |
| Frecuencia | ráfaga de 30, luego 5 por segundo | `demasiadas_solicitudes` y cierre |
| Claves incorrectas | 5 distintas (repetir la misma cuenta una vez) | `bloqueado` un minuto, para todos |

### Compatibilidad

`protocolo` sube solo con cambios incompatibles. Con versiones distintas, la aplicación no se conecta y dice cuál de las dos partes hay que actualizar. Los códigos de error desconocidos se toleran; añadir campos es compatible.
