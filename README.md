# luz-tecsom

Ingeniería inversa y firmware propio para una luz LED de dos tiras WS2812 (30 LEDs cada una, GRB) controlada por un ESP32.

| Carpeta | Contenido |
|---|---|
| [docs/HALLAZGOS_LUZ_LED.md](docs/HALLAZGOS_LUZ_LED.md) | Protocolo decodificado, tiempos medidos, conexión, callejones sin salida |
| [firmware/](firmware/) | Firmware en Rust (ESP32 clásico): Wi-Fi, web de configuración, API, OTA. Ver [firmware/docs/ALCANCE.md](firmware/docs/ALCANCE.md) y [firmware/docs/TAREA.md](firmware/docs/TAREA.md) |
| [firmware/docs/API.md](firmware/docs/API.md) | Documentación del API HTTP (rutas, autenticación, efectos, ejemplos con curl). La placa la sirve en `http://luz.local/api` |
| [herramientas/](herramientas/) | Sketches Arduino de lectura y prueba, scripts de captura y análisis, capturas de los modos de la app original |
