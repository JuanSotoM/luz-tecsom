# Arquitectura

El ESP32 es el único servidor y la única fuente de verdad. Cada aplicación abre una conexión hacia él; no escuchan en ningún puerto ni se hablan entre sí.

```mermaid
flowchart LR
    subgraph Computadoras
        M[App macOS]
        W[App Windows]
        L[App Linux]
    end
    subgraph ESP32
        H[Servidor HTTP y WebSocket<br/>web.rs, centro.rs]
        N[Lógica central<br/>luz_nucleo::servidor]
        V[(NVS<br/>config.rs)]
        F[Motor de efectos<br/>50 fps, núcleo 1]
    end
    M & W & L <-->|WebSocket| H
    H <--> N
    N -->|solo al cambiar la configuración| V
    N -->|estado general → color| F
    F -->|SPI + DMA| T[2 tiras WS2812]
```

## Componentes

| Carpeta | Qué es |
|---|---|
| [`nucleo/`](../nucleo) | Protocolo y lógica del servidor, sin E/S. La hora y las conexiones entran como parámetros |
| [`firmware/`](../firmware) | Firmware del ESP32 (Rust sobre ESP-IDF). Detalles en [firmware.md](firmware.md) |
| [`desktop/`](../desktop) | Aplicación de escritorio (Rust) |
| [`desktop/tests/soporte/`](../desktop/tests/soporte) | Simulador del ESP32: la lógica real del firmware detrás de un servidor de escritorio |

Que el firmware ya estuviera en Rust permite que la lógica que decide el color sea **el mismo código** en el dispositivo y en las pruebas, no una imitación.

### Aplicación de escritorio

```mermaid
flowchart LR
    D[Hilo dispositivos<br/>plataforma/*] -->|lecturas| A[Hilo detección<br/>antirrebote]
    A -->|último estado confirmado| R[Hilo red<br/>Tokio, red.rs]
    R <-->|WebSocket| E((ESP32))
    R -->|copia del estado| P[Hilo principal<br/>bandeja y ventana, app.rs]
    P -->|órdenes| R
```

- Todos los hilos están bloqueados esperando eventos; en reposo solo hay un heartbeat cada 10 s.
- El estado propio viaja por un canal que guarda **solo el último valor**: tras una caída se envía lo que ocurre ahora, nunca una cola de estados viejos.
- La ventana y su contexto gráfico existen solo mientras está abierta.
- La interfaz muestra la copia del estado del servidor. Un cambio se ve como guardado cuando llega su `ok`; si falla o no hay respuesta en 6 s, se avisa y vuelve el valor vigente. Sin conexión no se muestra el color anterior.

### Reconexión

Espera 1, 2, 4… hasta 30 s, con ±25 % de azar para que no vuelvan todos a la vez. Desde el segundo fallo se busca además el dispositivo por mDNS **por su identificador**, y si cambió de IP se guarda la nueva. Al despertar de una suspensión se reconecta de inmediato; lo detecta comparando el reloj de pared con el monótono en cada heartbeat. Si el dispositivo rechaza al cliente (no registrado, versión incompatible), se muestra el motivo y se reintenta cada minuto.

## Qué se guarda y dónde

| Dato | Lugar |
|---|---|
| Colores globales y brillo, clave (hash con sal), usuarios (nombre, color, hash del token), red Wi-Fi | NVS del ESP32 |
| Sesiones, estados, última comunicación, revisiones, modo manual | RAM del ESP32 |
| Identidad (UUID y token) y dispositivo elegido | Archivo del usuario en cada computadora, con permisos 0600 en macOS y Linux |

Cada usuario ocupa una entrada propia de NVS y solo se escribe la que cambió, uno a cinco segundos después del cambio. Los heartbeats y los cambios de disponibilidad nunca escriben en la flash. Un corte de corriente en esos segundos pierde ese último cambio.

## Seguridad

Proporcional a una luz de oficina en una red local:

- **Clave del dispositivo**: para registrarse y administrarlo. La define el primero en llegar; no hay clave de fábrica ni en el repositorio.
- **Token por instalación**: autoriza a hablar solo por uno mismo. El dispositivo guarda su hash.
- Validación de todo lo recibido, límites de tamaño, frecuencia y conexiones, y bloqueo tras claves fallidas.

Lo que **no** cubre: el tráfico no está cifrado, así que quien capture paquetes en la misma red puede ver la clave y los tokens. TLS en el ESP32 costaría decenas de KB de RAM por conexión, incompatible con 10 conexiones permanentes. El bloqueo por claves fallidas es global: alguien en la red podría usarlo para impedir registros nuevos, aunque no afecta a los ya registrados. Hasta que alguien define la clave, cualquiera en la red puede hacerlo.

## Decisiones

| Decisión | Alternativa descartada | Motivo |
|---|---|---|
| Varios mecanismos de detección, y basta uno | El mejor de cada sistema | En algunas computadoras con Windows el registro de privacidad no reflejaba el uso y la persona aparecía Libre estando en junta |
| Un WebSocket por cliente para todo | REST + SSE | SSE necesita otro canal para reportar; `esp_http_server` tiene una sola tarea y un handler que no retorna la ocupa. Con WebSocket, los envíos los hace un hilo aparte |
| Crate `nucleo` compartido | Definir el protocolo dos veces | Un solo contrato comprobado por el compilador, y pruebas contra la lógica real |
| `tray-icon` con `ksni` en Linux | Backend GTK | Sin GTK ni libappindicator: solo D-Bus |
| `egui` + `winit` + `glutin` | `eframe` | `eframe` supone una ventana permanente; aquí se crea y destruye dentro de un proceso que sigue vivo |
| Consulta mDNS propia y puntual | Biblioteca mDNS residente | No escucha en el puerto 5353 ni mantiene hilos, y no necesita permiso de entrada en el firewall |
| El cliente genera el token | Lo genera el servidor | El registro es idempotente aunque se pierda la respuesta |
| Formas distintas en el icono para luz, sin confirmar y sin conexión | Solo color | Se entiende sin distinguir colores. «Libre» y «en junta» comparten forma, por diseño: los distinguen el color, el texto al pasar el cursor y el menú |
| Al llenarse el registro, se elimina a mano | Borrar al más antiguo | El ESP32 no tiene reloj de pared para saber quién es «antiguo» |
| Rutas antiguas de color solo en modo manual | Eliminarlas | Se conserva el diagnóstico sin competir con el modo automático |
