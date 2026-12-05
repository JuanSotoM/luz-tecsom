# API de luz-esp32 (v0.2, versión simplificada)

Base: `http://luz.local` o la IP de la placa (aparece por serial en la línea `RED:`). JSON en las peticiones y en las respuestas. Los errores devuelven `{"error":"..."}` con código 400, 401, 413 o 500.

Proyecto de hobby: no hay usuarios ni administrador.

## Autenticación: una API key fija

```
luz-c7ae22622d55e8a2
```

- Está en el código (`API_KEY`, en `src/web.rs`). Para cambiarla, se edita ahí y se recompila o se sube por OTA.
- **Todas las rutas POST** la exigen: cabecera `X-API-Key: <key>` o `Authorization: Bearer <key>`. Sin la key, o con una incorrecta, responden `401`.
- Las rutas **GET** son públicas.
- La página web la recibe incrustada: el servidor reemplaza `__API_KEY__` en el HTML. Cualquiera que abra la página en tu red puede verla; es aceptable para este proyecto.

## Rutas

| Método | Ruta | Cuerpo → respuesta |
|---|---|---|
| GET | `/` | Página web |
| GET | `/api/estado` | `{encendido, brillo, tiras:[{efecto, color:[r,g,b], velocidad}]}` |
| GET | `/api/efectos` | `[{nombre, color: bool, velocidad: bool}]` |
| GET | `/api/info` | `{version, ip, modo, ssid, ssid_ap, rssi, heap_libre, uptime_s, particion, particion_estado}` |
| GET | `/api/wifi` | `{ssid, conectado, modo}` |
| GET | `/api/wifi/redes` | `[{ssid, rssi, canal, segura}]` |
| POST | `/api/encender` | `{"encendido": bool}` |
| POST | `/api/color` | `{"tira": 0\|1\|"todas", "rgb": [r,g,b], "brillo"?: 0-255}`: pasa la tira a color sólido y enciende la luz |
| POST | `/api/efecto` | `{"tira": …, "nombre": "arcoiris"\|"marquee"\|"color_water"\|"sirena"\|"ciclo"\|"respirar"\|"solido", "velocidad"?: 0-100, "color"?: [r,g,b]}`: enciende la luz |
| POST | `/api/brillo` | `{"brillo": 0-255}` |
| POST | `/api/oficina` | `{"estado": "libre"\|"en_junta"}`: `libre` pone las dos tiras en blanco y `en_junta` en rojo; enciende la luz |
| POST | `/api/wifi` | `{"ssid", "clave"}`: guarda la red y reconecta |
| POST | `/api/ota` | Cuerpo: el `.bin` crudo. Escribe la otra partición y reinicia |
| POST | `/api/reiniciar` | Reinicia la placa |

Las rutas POST de control responden con el `Estado` completo.

## Ejemplos con curl

```bash
KEY=luz-c7ae22622d55e8a2

# las dos tiras en rojo
curl -H "X-API-Key: $KEY" -H 'Content-Type: application/json' -d '{"tira":"todas","rgb":[255,0,0]}' http://luz.local/api/color

# tira 1 roja, tira 2 azul
curl -H "X-API-Key: $KEY" -H 'Content-Type: application/json' -d '{"tira":0,"rgb":[255,0,0]}' http://luz.local/api/color
curl -H "X-API-Key: $KEY" -H 'Content-Type: application/json' -d '{"tira":1,"rgb":[0,0,255]}' http://luz.local/api/color

# modo oficina
curl -H "X-API-Key: $KEY" -H 'Content-Type: application/json' -d '{"estado":"en_junta"}' http://luz.local/api/oficina
curl -H "X-API-Key: $KEY" -H 'Content-Type: application/json' -d '{"estado":"libre"}' http://luz.local/api/oficina

# efecto
curl -H "X-API-Key: $KEY" -H 'Content-Type: application/json' -d '{"tira":"todas","nombre":"arcoiris","velocidad":50}' http://luz.local/api/efecto

# apagar
curl -H "X-API-Key: $KEY" -H 'Content-Type: application/json' -d '{"encendido":false}' http://luz.local/api/encender

# OTA desde la terminal
curl -H "X-API-Key: $KEY" --data-binary @dist/luz-esp32-0.2.0.bin http://luz.local/api/ota
```
