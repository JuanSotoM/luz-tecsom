# Luz Tecsom — Desarrollo de aplicación de escritorio multiplataforma y firmware centralizado

> Especificación original del proyecto, tal como la entregó el usuario. Es la referencia que citan las tareas como `ESPEC §N`.

## 1. Contexto del proyecto

Analiza exhaustivamente el siguiente repositorio:

`git@github.com:JuanSotoM/luz-tecsom.git`

El proyecto consiste en un dispositivo físico basado en un ESP32 que controla una luz RGB y cuenta con un servidor que expone una API dentro de la red local.

Revisa la totalidad del repositorio, incluyendo:

- Arquitectura actual.
- Firmware del ESP32.
- API existente.
- Dependencias.
- Configuración de red.
- Capacidades y limitaciones del hardware.
- Mecanismos actuales de control de la luz.

A partir de este análisis, diseña e implementa una aplicación de escritorio multiplataforma escrita en Rust, así como las modificaciones necesarias al firmware del ESP32.

Tienes autorización para modificar, extender y refactorizar el firmware existente para cumplir con todos los requisitos descritos en este documento.

No te limites a utilizar la API actual. Si es necesario agregar endpoints, modificar el protocolo de comunicación o incorporar nuevas funcionalidades al firmware, hazlo.

## 2. Objetivo general

Desarrollar una aplicación de escritorio ligera, sencilla y de ejecución permanente en segundo plano, que permita a múltiples personas dentro de una misma oficina comunicar automáticamente su disponibilidad mediante una luz física compartida.

La aplicación deberá detectar cuando una persona está utilizando su cámara o micrófono, interpretar dicha actividad como un estado de junta y comunicarlo al ESP32.

El ESP32 deberá conocer el estado de todos los usuarios, determinar el estado general de la oficina y cambiar automáticamente el color de la luz física.

Cada usuario también podrá consultar desde su computadora quién se encuentra en junta y quién está disponible.

El sistema deberá funcionar completamente dentro de la red local, sin depender de servicios externos, infraestructura en la nube ni servidores adicionales.

## 3. Arquitectura obligatoria

Implementa una arquitectura cliente-servidor centralizada en el ESP32.

**El ESP32 será el servidor central y la única fuente de verdad del sistema.**

Todas las aplicaciones de escritorio se conectarán directamente al servidor expuesto por el firmware del ESP32.

La comunicación deberá seguir esta arquitectura:

- Cliente Rust en macOS → API del ESP32.
- Cliente Rust en Windows → API del ESP32.
- Cliente Rust en Linux → API del ESP32.
- ESP32 → Control de la luz física.

Todas las aplicaciones podrán enviar información y recibir actualizaciones desde el mismo servidor.

Ninguna aplicación de escritorio deberá:

- Exponer su propio servidor HTTP o WebSocket.
- Abrir puertos de entrada para atender solicitudes.
- Comunicarse directamente con otras aplicaciones de escritorio.
- Actuar como servidor o coordinador de otros usuarios.
- Implementar mecanismos de elección de líderes.
- Controlar directamente el color de la luz física.
- Depender de que otra computadora permanezca encendida.

No implementes una arquitectura peer-to-peer.

No utilices brokers externos, servidores adicionales, bases de datos externas ni servicios en la nube.

El ESP32 deberá funcionar de manera autónoma, independientemente de cuántas aplicaciones estén conectadas.

### 3.1. Responsabilidades del ESP32

- Exponer la API centralizada.
- Registrar e identificar usuarios.
- Administrar las sesiones activas.
- Mantener los estados individuales.
- Administrar los colores individuales.
- Administrar los colores globales.
- Detectar usuarios desconectados.
- Resolver conflictos de configuración.
- Calcular el estado general de la oficina.
- Determinar y aplicar el color de la luz física.
- Notificar cambios a todos los clientes.
- Persistir las configuraciones necesarias.
- Recuperar las configuraciones después de un reinicio.

### 3.2. Responsabilidades de la aplicación Rust

- Detectar localmente la actividad de la cámara y el micrófono.
- Determinar el estado personal del usuario.
- Reportar su estado a la API del ESP32.
- Mantener activa su sesión mediante heartbeats.
- Recibir actualizaciones desde el ESP32.
- Visualizar el estado de los demás usuarios.
- Permitir modificar configuraciones personales y globales.
- Actualizar el tray icon.
- Gestionar el inicio automático.
- Reconectarse automáticamente ante pérdidas de conectividad.

La aplicación Rust no deberá ser responsable de calcular de manera autoritativa el estado general ni de decidir qué color debe mostrar la luz física. Deberá utilizar el estado calculado y publicado por el ESP32.

## 4. Compatibilidad multiplataforma

La aplicación deberá funcionar en:

- Windows.
- macOS.
- Linux.

Considera las arquitecturas de procesador pertinentes para cada sistema operativo, incluyendo Apple Silicon en macOS.

Mantén una base de código compartida para la lógica de negocio, comunicación, configuración y sincronización.

Implementa módulos específicos por sistema operativo únicamente cuando sea necesario, principalmente para:

- Detección de actividad de cámara.
- Detección de actividad de micrófono.
- Integración con el system tray.
- Inicio automático.
- Permisos del sistema.
- Suspensión y reactivación.

Investiga los mecanismos nativos disponibles en cada plataforma antes de seleccionar una implementación.

No asumas que existe una API universal para detectar la utilización de cámaras y micrófonos.

## 5. Stack tecnológico y buenas prácticas

La aplicación deberá desarrollarse en Rust, siguiendo las buenas prácticas y convenciones del lenguaje.

Prioriza:

- Código idiomático.
- Arquitectura modular.
- Separación de responsabilidades.
- Seguridad de memoria.
- Manejo adecuado de concurrencia.
- Manejo explícito de errores.
- Bajo consumo de CPU y memoria.
- Dependencias mínimas.
- Facilidad de mantenimiento.
- Pruebas automatizadas.
- Logging estructurado.
- Configuraciones tipadas.
- Uso de `cargo fmt`.
- Uso de `cargo clippy`.
- Uso de `cargo test`.

Evita el uso innecesario de `unsafe`. Cuando sea indispensable utilizarlo para interactuar con APIs nativas, encapsula y documenta su funcionamiento.

Evalúa bibliotecas como:

- `tray-icon` para la integración con el system tray.
- `egui` u otras alternativas ligeras para la interfaz gráfica.
- Tokio para operaciones asíncronas.
- Serde para serialización y deserialización.
- Bibliotecas apropiadas para descubrimiento mediante mDNS.

Estas bibliotecas son únicamente referencias iniciales. Tienes libertad para seleccionar alternativas más adecuadas después de evaluar su mantenimiento, estabilidad y compatibilidad.

Evita Electron y motores de navegador embebidos si existe una alternativa suficientemente estable y ligera.

No introduzcas dependencias, abstracciones o patrones arquitectónicos innecesarios.

El objetivo es construir una pequeña utilidad de escritorio, no una plataforma empresarial compleja.

## 6. Detección automática del estado personal

La aplicación deberá monitorear si la cámara o el micrófono están siendo utilizados por otras aplicaciones del sistema operativo.

### 6.1. Reglas de detección

- Cámara y micrófono inactivos: Libre.
- Cámara activa: En junta.
- Micrófono activo: En junta.
- Cámara y micrófono activos: En junta.

La detección deberá funcionar independientemente de la aplicación que esté utilizando los dispositivos, siempre que las capacidades del sistema operativo lo permitan.

Considera aplicaciones como:

- Microsoft Teams.
- Zoom.
- Google Meet.
- Slack.
- Discord.
- WhatsApp.
- FaceTime.
- Aplicaciones de videoconferencia ejecutadas desde navegadores web.

No implementes una detección basada exclusivamente en nombres de procesos o aplicaciones abiertas, ya que tener una aplicación abierta no necesariamente significa que el usuario está en una reunión.

Prioriza la detección real de utilización de los dispositivos.

### 6.2. Estabilidad de la detección

Implementa mecanismos de debounce para evitar cambios constantes provocados por activaciones momentáneas de la cámara o el micrófono.

Considera:

- Activaciones breves de dispositivos.
- Desactivaciones temporales durante una reunión.
- Cambios entre dispositivos.
- Conexión y desconexión de cámaras externas.
- Conexión y desconexión de micrófonos externos.
- Uso de audífonos Bluetooth.
- Suspensión y reactivación del sistema.

Define tiempos razonables para confirmar las transiciones entre estados.

Evita realizar consultas excesivas al sistema operativo.

Utiliza mecanismos basados en eventos cuando estén disponibles.

### 6.3. Privacidad

La aplicación no deberá:

- Grabar audio.
- Capturar imágenes.
- Grabar video.
- Almacenar contenido multimedia.
- Transmitir audio o video.
- Monitorear el contenido de las conversaciones.

Únicamente deberá consultar si los dispositivos están siendo utilizados.

Tampoco deberá transmitir al ESP32 información innecesaria sobre las aplicaciones o procesos que utilizan la cámara o el micrófono.

El ESP32 únicamente necesita conocer el estado de disponibilidad del usuario.

### 6.4. Limitaciones técnicas

Investiga y documenta las limitaciones reales de detección en cada sistema operativo.

Considera que un micrófono silenciado dentro de una aplicación podría continuar estando reservado por esa aplicación y que una persona podría permanecer en una reunión sin utilizar su cámara ni su micrófono.

Si no es posible determinar el estado por falta de permisos o limitaciones técnicas, utiliza el estado Desconocido en lugar de reportar incorrectamente que el usuario está libre.

Valida la viabilidad de esta funcionalidad antes de avanzar con la implementación completa, ya que representa uno de los requisitos más importantes del proyecto.

## 7. Estados de los usuarios

Cada usuario deberá tener uno de los siguientes estados:

### Libre

La aplicación está conectada y no detecta actividad de la cámara ni del micrófono.

### En junta

La aplicación está conectada y detecta actividad de la cámara, el micrófono o ambos.

### Desconectado

El ESP32 no ha recibido comunicación del usuario durante el tiempo de expiración establecido.

### Desconocido

La aplicación está conectada, pero no puede determinar de manera confiable la actividad de los dispositivos.

El estado Desconocido deberá diferenciarse claramente del estado Libre.

## 8. Configuración de colores

El sistema deberá manejar tres tipos de colores.

### 8.1. Color libre — Global

Representa que todas las personas conectadas y con estado conocido se encuentran libres.

Características:

- Es compartido por todos los usuarios.
- Puede ser modificado desde cualquier aplicación.
- Se almacena en el ESP32.
- Se sincroniza automáticamente con todos los clientes.

### 8.2. Color de junta individual — Personal

Cada usuario podrá seleccionar un color que lo represente cuando sea la única persona que se encuentra en junta.

Características:

- Es independiente para cada usuario.
- Se almacena en el ESP32.
- Puede ser modificado por el usuario correspondiente.
- Es conocido por todas las aplicaciones conectadas.
- Se sincroniza automáticamente cuando se modifica.

Los colores individuales no deberán reemplazar los colores personales de otros usuarios.

### 8.3. Color de junta múltiple — Global

Representa que dos o más personas se encuentran simultáneamente en junta.

Características:

- Es compartido por todos los usuarios.
- Puede ser modificado desde cualquier aplicación.
- Se almacena en el ESP32.
- Tiene prioridad sobre los colores individuales cuando existen dos o más personas en junta.
- Se sincroniza automáticamente con todos los clientes.

### 8.4. Sincronización

Los colores globales deberán existir una sola vez dentro del ESP32.

Las aplicaciones podrán mantener una copia local para fines de visualización, pero el valor almacenado en el ESP32 siempre será el autoritativo.

Cuando un usuario modifique un color global, todos los demás clientes deberán recibir automáticamente el nuevo valor.

Implementa un mecanismo para resolver modificaciones simultáneas y evitar inconsistencias.

Los colores deberán validarse utilizando un formato estandarizado, como RGB o hexadecimal.

## 9. Lógica de control de la luz física

El ESP32 deberá calcular el color de la luz utilizando los estados de los usuarios conectados.

| Personas en junta | Color de la luz |
|---|---|
| Ninguna, con disponibilidad conocida | Color libre global |
| Una | Color individual de esa persona |
| Dos o más | Color global de junta múltiple |

Ejemplo de configuración:

- Salvador: azul.
- Gerardo: verde.
- Juan: morado.
- Color libre global: blanco.
- Color de junta múltiple: rojo.

Comportamiento esperado:

- Todos libres: blanco.
- Salvador en junta: azul.
- Gerardo en junta: verde.
- Juan en junta: morado.
- Salvador y Gerardo en junta: rojo.
- Todos en junta: rojo.
- Salvador termina su junta y Gerardo continúa: verde.
- Todos terminan sus juntas: blanco.

Cuando una persona modifique su color individual mientras es la única persona en junta, la luz deberá actualizarse automáticamente.

Cuando se modifique un color global que corresponda al estado actual, la luz también deberá actualizarse inmediatamente.

Define y documenta el comportamiento de la luz cuando:

- No existen usuarios conectados.
- Existen usuarios con estado desconocido.
- Un usuario pierde conectividad mientras está en junta.
- El ESP32 acaba de reiniciarse.

No presentes una disponibilidad confirmada cuando no exista información suficiente para determinarla.

La aplicación de escritorio nunca deberá enviar directamente una instrucción para establecer el color operativo de la luz. Únicamente deberá enviar su estado o modificar una configuración autorizada.

El ESP32 será el único responsable de calcular y aplicar el color final.

## 10. Identificación de usuarios

Durante la configuración inicial, cada persona deberá proporcionar su nombre.

Cada instalación deberá generar un identificador único y persistente, preferentemente mediante UUID.

No utilices el nombre del usuario como identificador primario, ya que pueden existir nombres duplicados o modificaciones posteriores.

El ESP32 deberá administrar información equivalente a:

- Identificador del usuario.
- Nombre.
- Color individual.
- Estado actual.
- Estado de conexión.
- Última comunicación.
- Sesión activa.

La información temporal deberá mantenerse en memoria RAM cuando sea posible.

Las configuraciones persistentes deberán almacenarse utilizando un mecanismo apropiado de memoria no volátil.

El usuario deberá conservar su identidad y configuración después de cerrar la aplicación, reiniciar su computadora o actualizar el software.

Evalúa también un mecanismo sencillo para eliminar usuarios antiguos que ya no utilicen el sistema, evitando el crecimiento indefinido del registro de usuarios dentro del ESP32.

## 11. API del firmware

Analiza la API existente y extiéndela para soportar las funcionalidades requeridas.

La API deberá permitir, como mínimo:

- Registrar un usuario.
- Recuperar la configuración de un usuario.
- Modificar el nombre de un usuario.
- Modificar el color individual.
- Reportar el estado personal.
- Enviar heartbeats.
- Consultar los usuarios registrados.
- Consultar los usuarios conectados.
- Consultar los estados individuales.
- Consultar la configuración global.
- Modificar la configuración global.
- Consultar el estado general de la oficina.
- Consultar el color actual de la luz.
- Recibir notificaciones de cambios.
- Consultar información básica del dispositivo.
- Verificar el estado y disponibilidad del servidor.

Diseña los endpoints respetando las convenciones existentes del repositorio cuando sean adecuadas.

Utiliza operaciones idempotentes siempre que sea posible.

Valida las solicitudes recibidas y maneja correctamente:

- Datos inválidos.
- Identificadores desconocidos.
- Solicitudes duplicadas.
- Modificaciones concurrentes.
- Clientes desconectados.
- Versiones incompatibles del protocolo.
- Límites de conexiones simultáneas.

Considera una versión explícita de la API para facilitar futuras actualizaciones del firmware y las aplicaciones.

Documenta completamente los contratos de comunicación, estructuras de datos, respuestas y errores.

## 12. Comunicación en tiempo real

Evalúa una API REST complementada con WebSockets, Server-Sent Events u otro mecanismo adecuado para recibir actualizaciones en tiempo real.

La decisión deberá considerar las capacidades reales del ESP32:

- Memoria RAM disponible.
- Procesamiento.
- Número de conexiones simultáneas.
- Tamaño de mensajes.
- Estabilidad de conexiones persistentes.
- Consumo de recursos.
- Complejidad de implementación.

Prioriza mecanismos basados en eventos sobre polling constante.

Los clientes deberán recibir actualizaciones cuando:

- Un usuario se conecta.
- Un usuario se desconecta.
- Un usuario inicia una junta.
- Un usuario termina una junta.
- Un usuario modifica su nombre.
- Un usuario modifica su color individual.
- Se modifica un color global.
- Cambia el estado general.
- Cambia el color de la luz.

La conexión deberá ser iniciada siempre por el cliente Rust hacia el ESP32.

El cliente no deberá exponer ningún servidor para recibir estas actualizaciones.

Al conectarse o reconectarse, cada aplicación deberá obtener una fotografía completa del estado actual antes de procesar nuevos eventos.

Implementa una estrategia sencilla de versionado o revisiones para detectar eventos perdidos y recuperar la sincronización.

Evita transmitir repetidamente información que no ha cambiado.

## 13. Heartbeats y administración de sesiones

Implementa un mecanismo de heartbeats para que el ESP32 pueda determinar si cada aplicación continúa conectada.

Cada cliente deberá reportar periódicamente su disponibilidad y estado.

Como referencia inicial, evalúa:

- Heartbeat cada 10 segundos.
- Expiración de sesión después de 30 segundos sin comunicación.

Estos valores son orientativos y podrán ajustarse después de evaluar la arquitectura y los recursos disponibles.

El ESP32 deberá detectar automáticamente cuando:

- Una computadora se apaga.
- Una computadora entra en suspensión.
- La aplicación se cierra inesperadamente.
- El usuario pierde conectividad.
- La red deja de estar disponible.

Un usuario desconectado no deberá permanecer indefinidamente en junta.

Cuando una sesión expire, el ESP32 deberá actualizar el estado del usuario, recalcular el estado general y notificar a los demás clientes.

Después de un reinicio del ESP32, las configuraciones deberán recuperarse, pero los estados de disponibilidad deberán reconstruirse conforme los clientes vuelvan a conectarse.

No restaures sesiones antiguas como si continuaran activas.

## 14. Persistencia y recursos del ESP32

Toma en consideración las limitaciones de memoria, procesamiento y almacenamiento del hardware.

Utiliza memoria no volátil, preferentemente NVS si resulta compatible con el firmware actual, para almacenar:

- Configuración global.
- Identificadores persistentes.
- Nombres de usuarios.
- Colores individuales.
- Configuración relevante del dispositivo.

Utiliza memoria RAM para almacenar:

- Heartbeats.
- Sesiones activas.
- Estados temporales.
- Información de conexión.
- Información necesaria para distribuir eventos.

Evita escribir continuamente en la memoria flash, especialmente durante heartbeats o cambios temporales de disponibilidad.

Implementa límites razonables para:

- Número de usuarios registrados.
- Número de clientes conectados simultáneamente.
- Tamaño de los mensajes.
- Longitud de los nombres.
- Frecuencia de solicitudes.
- Uso de memoria.

Determina y documenta estos límites después de analizar y probar el hardware.

No asumas que el ESP32 puede administrar una cantidad ilimitada de conexiones.

## 15. Descubrimiento automático del ESP32

La aplicación deberá facilitar la conexión inicial con el dispositivo físico.

Evalúa el uso de mDNS/DNS-SD para permitir que los clientes descubran automáticamente el servidor dentro de la red local.

Evita que los usuarios tengan que conocer o configurar manualmente una dirección IP en condiciones normales.

Si el descubrimiento automático no funciona, proporciona una alternativa para ingresar manualmente:

- Dirección IP.
- Hostname.

La aplicación deberá manejar:

- Cambios de dirección IP del ESP32.
- Reinicios del dispositivo.
- Cambios de red.
- Pérdidas temporales de conectividad.
- Suspensión y reactivación de la computadora.
- Reconexiones automáticas.

Si existen varios dispositivos compatibles dentro de la red, permite seleccionar uno durante la configuración inicial.

Recuerda que las aplicaciones no necesitan descubrirse entre ellas. Únicamente necesitan descubrir y conectarse al ESP32.

## 16. Interfaz de usuario

La aplicación deberá contar con una interfaz minimalista, moderna, intuitiva y ligera.

No deberá existir una ventana principal permanentemente abierta.

La interacción cotidiana se realizará mediante un system tray icon.

Evita dashboards complejos, barras de navegación, pantallas innecesarias o elementos que no aporten valor a la funcionalidad principal.

### 16.1. System tray

La aplicación deberá integrarse en:

- macOS: barra superior de menús.
- Windows: área de notificaciones de la barra de tareas.
- Linux: system tray o mecanismo equivalente compatible con el entorno de escritorio.

Documenta las limitaciones de compatibilidad entre los distintos entornos de escritorio de Linux.

En macOS, evita mostrar un icono permanente en el Dock cuando la aplicación se encuentre ejecutándose en segundo plano.

### 16.2. Menú principal

Al seleccionar el tray icon, el usuario deberá poder visualizar:

- Estado general de la oficina.
- Estado personal.
- Estado de conexión con el ESP32.
- Lista de usuarios.
- Estado individual de cada usuario.
- Color individual de cada usuario.
- Acceso a configuración.
- Opción para activar o desactivar el inicio automático.
- Opción para salir de la aplicación.

Ejemplo conceptual:

Luz Tecsom

Conectado al dispositivo

Estado general: 2 personas en junta

Usuarios:
- Salvador — En junta.
- Gerardo — Libre.
- Juan — En junta.
- Miguel — Desconectado.

Configuración

Iniciar automáticamente ✓

Salir

Utiliza indicadores visuales sencillos para distinguir los estados.

El estado de disponibilidad deberá poder identificarse rápidamente, sin necesidad de abrir una ventana adicional.

### 16.3. Ventana de configuración

La ventana de configuración deberá ser pequeña y contener únicamente los elementos necesarios.

Configuración personal:

- Nombre del usuario.
- Selector de color de junta individual.

Configuración global:

- Selector de color libre.
- Selector de color de junta múltiple.

Preferencias de la aplicación:

- Activar o desactivar inicio automático.

Conexión:

- Estado de conexión.
- Dispositivo seleccionado.
- Opción de cambiar el dispositivo o configurar manualmente su dirección.

La configuración de conexión deberá mantenerse discreta y no agregar complejidad innecesaria.

Diferencia visualmente la configuración personal de la configuración global.

Indica claramente que modificar un color global afectará a todos los usuarios conectados.

Los cambios deberán sincronizarse automáticamente con el ESP32.

Si un cambio no puede guardarse en el servidor, informa al usuario. No muestres una configuración local como si hubiera sido aplicada correctamente al sistema completo.

## 17. Comportamiento del tray icon

El tray icon deberá reflejar el estado general de la oficina, utilizando el mismo color determinado por el ESP32 para la luz física.

Reglas:

- Todos libres: color libre global.
- Una persona en junta: color individual de esa persona.
- Dos o más personas en junta: color global de junta múltiple.
- Sin conexión: indicador visual diferenciado.
- Estado general desconocido: indicador visual diferenciado.

Ejemplo:

Si Salvador tiene configurado azul y es la única persona en junta, todos los clientes deberán mostrar el tray icon azul.

Si posteriormente Gerardo inicia una junta, todos los tray icons deberán cambiar al color global de junta múltiple.

Si Salvador termina su junta y Gerardo continúa, todos los tray icons deberán cambiar al color individual de Gerardo.

No es suficiente con representar únicamente el estado del usuario local. Todos los tray icons deberán reflejar el estado general autoritativo publicado por el ESP32.

Diseña un icono sencillo y fácilmente reconocible, preferentemente basado en una luz o indicador circular.

Considera:

- Modo claro.
- Modo oscuro.
- Diferentes resoluciones de pantalla.
- Escalado HiDPI.
- Restricciones de personalización de cada sistema operativo.
- Contraste de colores como blanco o negro.
- Accesibilidad.

Cuando el sistema operativo limite el uso de colores personalizados, implementa la alternativa más adecuada y documenta la limitación.

## 18. Inicio automático y ejecución en segundo plano

La aplicación deberá poder iniciarse automáticamente cuando el usuario inicie sesión en su computadora.

Esta funcionalidad deberá ser configurable directamente desde el menú del tray icon.

Requisitos:

- Iniciar sin mostrar ventanas innecesarias.
- Ejecutarse permanentemente en segundo plano.
- Restaurar la configuración anterior.
- Conectarse automáticamente al ESP32.
- Iniciar el monitoreo de los dispositivos.
- Evitar instancias duplicadas.
- Consumir la menor cantidad posible de recursos.
- Recuperarse después de una suspensión.
- Liberar correctamente los recursos al finalizar.

Cerrar la ventana de configuración no deberá detener la aplicación.

La aplicación únicamente deberá finalizar cuando el usuario seleccione explícitamente la opción Salir o cuando el sistema operativo termine su ejecución.

Cuando sea posible, al salir deberá notificar al ESP32 para cerrar su sesión sin esperar a la expiración del heartbeat.

## 19. Seguridad y privacidad de la comunicación

Aunque el sistema está diseñado para funcionar dentro de una red local, no asumas que todos los dispositivos de dicha red son confiables.

Implementa mecanismos de seguridad proporcionales a la naturaleza y capacidades del proyecto.

Considera:

- Identificación confiable de clientes.
- Autorización para modificar estados individuales.
- Protección contra suplantación de usuarios.
- Validación de entradas.
- Protección contra solicitudes excesivas.
- Límites de conexiones.
- Protección de la configuración global.
- Emparejamiento sencillo con el dispositivo.
- Almacenamiento adecuado de credenciales, si son necesarias.

Un usuario no deberá poder modificar el estado personal de otro usuario simplemente proporcionando su identificador.

Evalúa qué mecanismos de autenticación y protección de transporte son viables en el ESP32 sin introducir complejidad desproporcionada.

No almacenes secretos innecesariamente ni incluyas credenciales reales dentro del repositorio.

No expongas el servidor del ESP32 a internet.

No incorpores telemetría externa, servicios de seguimiento ni recopilación innecesaria de información.

## 20. Manejo de errores y reconexión

La aplicación deberá ser tolerante a fallos.

Implementa reconexiones automáticas utilizando intervalos razonables y mecanismos de backoff.

Contempla los siguientes escenarios:

- ESP32 apagado.
- ESP32 reiniciado.
- Red Wi-Fi desconectada.
- Cambio de red.
- Cambio de dirección IP.
- Aplicación suspendida.
- Sesión expirada.
- Evento perdido.
- Configuración desactualizada.
- Respuesta inválida.
- Permisos insuficientes.
- Firmware incompatible.

La aplicación deberá continuar monitoreando localmente el estado de la cámara y el micrófono incluso cuando pierda conexión temporalmente con el ESP32.

Al recuperar la conexión, deberá reportar su estado actual y recuperar la configuración y el estado general actualizados.

Evita reenviar indiscriminadamente estados antiguos que ya no representan la situación real.

## 21. Modificaciones al firmware existente

Tienes autorización explícita para modificar, extender y refactorizar el firmware del repositorio original.

El propósito de estas modificaciones es convertir el ESP32 en el servidor central capaz de administrar todas las aplicaciones conectadas.

Antes de realizar cambios:

1. Analiza la implementación existente.
2. Identifica las limitaciones de la API actual.
3. Identifica las capacidades del hardware.
4. Determina las funcionalidades que pueden reutilizarse.
5. Define las modificaciones necesarias.
6. Evalúa el impacto sobre las funcionalidades existentes.

Implementa los cambios necesarios para cumplir con la arquitectura descrita.

Conserva las funcionalidades actuales siempre que sean compatibles con el nuevo comportamiento.

Revisa especialmente los endpoints existentes que permitan modificar directamente el color de la luz. No deberán competir con el nuevo mecanismo centralizado ni permitir que clientes antiguos generen inconsistencias.

Si es necesario mantener un mecanismo de control manual para diagnóstico, deberá estar claramente separado del funcionamiento automático y contar con las protecciones correspondientes.

No realices una reescritura completa del firmware si es posible extender adecuadamente su implementación actual.

Mantén el lenguaje, framework y herramientas actuales del firmware cuando resulten adecuados. El requisito de utilizar Rust aplica obligatoriamente a la aplicación de escritorio, no implica reescribir el firmware en Rust.

## 22. Organización del repositorio

Prioriza mantener tanto el firmware como la aplicación de escritorio dentro del mismo repositorio, claramente separados.

Evalúa una organización conceptual como la siguiente:

```
luz-tecsom/
├── firmware/
├── desktop/
│   ├── src/
│   │   ├── platform/
│   │   │   ├── macos/
│   │   │   ├── windows/
│   │   │   └── linux/
│   │   ├── detection/
│   │   ├── networking/
│   │   ├── configuration/
│   │   ├── state/
│   │   └── ui/
│   ├── tests/
│   └── Cargo.toml
├── docs/
├── .github/
│   └── workflows/
└── README.md
```

Esta estructura es únicamente una referencia conceptual.

Adapta la organización a la estructura real del repositorio después de analizarlo.

Evita reorganizar innecesariamente archivos existentes o romper los procesos actuales de compilación y despliegue del firmware.

Mantén una separación clara entre:

- Código del firmware.
- Código de la aplicación.
- Integraciones específicas por sistema operativo.
- Documentación.
- Pruebas.
- Automatizaciones de compilación.
- Contratos de comunicación.

## 23. Pruebas y escenarios de validación

Implementa pruebas unitarias y de integración para la lógica principal.

Contempla, como mínimo, los siguientes escenarios:

### Estados y colores

- Un usuario conectado y libre.
- Un usuario conectado y en junta.
- Múltiples usuarios conectados y libres.
- Dos usuarios iniciando una junta simultáneamente.
- Una persona terminando su junta mientras otra continúa.
- Todos los usuarios terminando sus juntas.
- Cambio del color individual durante una junta.
- Cambio del color libre global.
- Cambio del color de junta múltiple.
- Modificaciones simultáneas de configuración global.
- Usuario con estado desconocido.

### Conectividad

- Instalación de un nuevo cliente.
- Reconexión de un cliente existente.
- Usuario que pierde conexión mientras está en junta.
- Usuario que apaga su computadora.
- Usuario que suspende su computadora.
- Reinicio del ESP32.
- Cambio de dirección IP del ESP32.
- Pérdida temporal de conectividad.
- Eventos duplicados.
- Eventos perdidos.
- Expiración de sesiones.

### Detección de dispositivos

- Cámara activa sin micrófono.
- Micrófono activo sin cámara.
- Ambos dispositivos activos.
- Ambos dispositivos inactivos.
- Activaciones breves.
- Micrófono silenciado.
- Cambios de dispositivos.
- Permisos insuficientes.
- Diferentes aplicaciones de videoconferencia.

### Compatibilidad

- Clientes de macOS y Windows conectados simultáneamente.
- Clientes de Linux y Windows conectados simultáneamente.
- Clientes de los tres sistemas operativos conectados simultáneamente.
- Múltiples clientes realizando operaciones concurrentes.

### Firmware

- Persistencia de configuración.
- Recuperación después de un reinicio.
- Expiración de usuarios.
- Consumo de memoria.
- Estabilidad con múltiples conexiones.
- Solicitudes inválidas.
- Protección contra suplantación de usuarios.
- Funcionamiento continuo durante periodos prolongados.

Verifica que todos los clientes converjan hacia el mismo estado y que la luz física no presente cambios erráticos, conflictos o inconsistencias.

## 24. Rendimiento y eficiencia

La aplicación deberá diseñarse para permanecer abierta durante toda la jornada laboral sin afectar perceptiblemente el rendimiento de la computadora.

Prioriza:

- Bajo consumo de CPU en reposo.
- Bajo consumo de memoria RAM.
- Bajo consumo energético.
- Tráfico de red mínimo.
- Comunicación basada en eventos cuando sea posible.
- Tamaño reducido del ejecutable.
- Inicio rápido.
- Ausencia de procesos secundarios innecesarios.

Evita ciclos de polling agresivos, bucles de espera activa y renderizado continuo de interfaces que no están visibles.

Mide y documenta el consumo de recursos de la aplicación y del ESP32 durante las pruebas.

No establezcas afirmaciones de rendimiento sin haberlas medido.

## 25. Distribución e instalación

Prepara mecanismos de compilación, distribución e instalación para los tres sistemas operativos.

### Windows

- Ejecutable o instalador distribuible.
- Integración con el área de notificaciones.
- Inicio automático configurable.
- Desinstalación sencilla.

### macOS

- Aplicación empaquetada en formato `.app`.
- Distribución mediante un mecanismo apropiado.
- Compatibilidad con Apple Silicon.
- Evaluar compatibilidad con Intel.
- Integración con la barra de menús.
- Inicio automático configurable.
- Consideraciones de permisos, firma y notarización.

### Linux

- Formato de distribución apropiado.
- Integración con entornos de escritorio compatibles.
- Inicio automático configurable.
- Documentación de dependencias y requisitos.

Evalúa la automatización de compilaciones mediante GitHub Actions.

Prepara builds de release optimizados para cada plataforma.

Considera que compilar correctamente una aplicación no significa que todas sus funcionalidades estén verificadas en el sistema operativo correspondiente.

Diferencia claramente entre plataformas compiladas, plataformas probadas y plataformas pendientes de validación.

## 26. Documentación

Genera documentación suficiente para que otro desarrollador pueda comprender, mantener y extender el sistema.

Incluye:

- README principal.
- Arquitectura general.
- Diagrama de comunicación.
- Documentación del firmware.
- Documentación de la API.
- Contratos y estructuras de datos.
- Reglas de estados y colores.
- Funcionamiento de los heartbeats.
- Estrategia de persistencia.
- Estrategia de reconexión.
- Instrucciones de compilación del firmware.
- Instrucciones de instalación y actualización del firmware.
- Instrucciones de compilación de la aplicación Rust.
- Instrucciones de instalación por sistema operativo.
- Permisos necesarios.
- Guía básica para usuarios.
- Limitaciones conocidas.
- Solución de problemas frecuentes.
- Registro de pruebas realizadas.
- Decisiones técnicas relevantes y su justificación.

## 27. Metodología de trabajo

Ejecuta el proyecto siguiendo estas etapas:

### Fase 1 — Análisis

- Revisar el repositorio existente.
- Identificar el modelo y capacidades del ESP32.
- Analizar la API actual.
- Identificar funcionalidades reutilizables.
- Investigar la viabilidad de detección de cámara y micrófono en los tres sistemas operativos.

### Fase 2 — Validación técnica

- Construir pruebas de concepto para los mecanismos de detección.
- Evaluar las bibliotecas para system tray e interfaz gráfica.
- Evaluar las capacidades del servidor del ESP32.
- Determinar el protocolo de comunicación más adecuado.
- Identificar riesgos y limitaciones.

### Fase 3 — Diseño

- Definir la arquitectura definitiva.
- Definir el modelo de datos.
- Definir el protocolo de comunicación.
- Definir las reglas de sincronización.
- Definir la lógica centralizada de estados.
- Definir la organización del código.

### Fase 4 — Firmware

- Extender la API.
- Implementar registro de usuarios.
- Implementar administración de sesiones.
- Implementar heartbeats.
- Implementar configuración global e individual.
- Implementar persistencia.
- Implementar cálculo centralizado del color.
- Implementar distribución de eventos.
- Implementar descubrimiento en red.

### Fase 5 — Aplicación Rust

- Implementar detección de dispositivos.
- Implementar comunicación con el ESP32.
- Implementar administración de configuración.
- Implementar sincronización de estados.
- Implementar system tray.
- Implementar interfaz de configuración.
- Implementar inicio automático.
- Implementar reconexiones.

### Fase 6 — Validación

- Ejecutar pruebas automatizadas.
- Validar sincronización entre clientes.
- Validar funcionamiento multiplataforma.
- Validar escenarios de desconexión.
- Evaluar consumo de recursos.
- Corregir errores identificados.

### Fase 7 — Distribución y documentación

- Preparar builds de release.
- Preparar mecanismos de instalación.
- Documentar el sistema.
- Documentar limitaciones y resultados de las pruebas.

No avances directamente a implementar todas las funcionalidades sin comprender primero el repositorio y validar los componentes técnicamente críticos.

## 28. Criterios de aceptación

El proyecto se considerará funcional cuando:

- El ESP32 opere como servidor central autónomo.
- Todas las aplicaciones se conecten directamente al ESP32.
- Ninguna aplicación exponga su propio servidor.
- No exista comunicación directa entre clientes.
- Los usuarios puedan registrar su nombre y color individual.
- Los usuarios puedan modificar los colores globales.
- Los cambios globales se sincronicen entre todos los clientes.
- La aplicación detecte la utilización de cámaras y micrófonos conforme a las capacidades verificadas de cada plataforma.
- Los estados se reporten automáticamente al ESP32.
- El ESP32 determine el color correcto de la luz.
- Todos los tray icons reflejen el mismo estado general.
- Los usuarios puedan visualizar la disponibilidad de otras personas.
- Los usuarios desconectados sean detectados automáticamente.
- Las configuraciones persistan después de reinicios.
- La aplicación pueda iniciarse automáticamente.
- La interfaz sea sencilla y ligera.
- El sistema funcione sin internet.
- El sistema no dependa de ninguna computadora específica.
- Exista documentación suficiente para instalar, mantener y extender el proyecto.

## 29. Entregables

Entrega:

1. Análisis técnico del repositorio existente.
2. Arquitectura definitiva y justificación.
3. Código fuente completo de la aplicación en Rust.
4. Firmware del ESP32 actualizado.
5. API documentada.
6. Diagramas de arquitectura y comunicación.
7. Pruebas unitarias y de integración.
8. Automatización de compilaciones.
9. Mecanismos de instalación multiplataforma.
10. Documentación técnica.
11. Guía de usuario.
12. Resultados de pruebas y mediciones.
13. Limitaciones conocidas y funcionalidades pendientes de validación.

Trabaja en una rama de desarrollo independiente. No modifiques directamente la rama principal ni realices despliegues o actualizaciones sobre dispositivos físicos existentes sin autorización explícita.

## 30. Principios finales

Prioriza durante todo el proyecto:

- Simplicidad.
- Estabilidad.
- Bajo consumo de recursos.
- Privacidad.
- Seguridad.
- Facilidad de instalación.
- Facilidad de mantenimiento.
- Consistencia entre clientes.
- Tolerancia a fallos.
- Independencia de servicios externos.
- Aprovechamiento del hardware existente.

Tienes libertad para tomar decisiones técnicas, seleccionar bibliotecas y modificar el firmware cuando identifiques soluciones más eficientes, siempre que respetes los requisitos funcionales y la arquitectura centralizada.

Evita la sobreingeniería.

El resultado esperado es una utilidad de escritorio pequeña, nativa, confiable y prácticamente invisible durante su funcionamiento cotidiano.

Recuerda que la arquitectura central del proyecto es:

**ESP32 como servidor único y autoritativo. Aplicaciones Rust como clientes exclusivamente.**

No te limites a generar una propuesta conceptual. Analiza el repositorio, diseña la solución, implementa las funcionalidades, ejecuta las pruebas disponibles y documenta los resultados.

No inventes capacidades del hardware, resultados de pruebas ni funcionalidades que no hayan sido verificadas. Identifica claramente cualquier aspecto que requiera validación física o acceso a un sistema operativo específico.
