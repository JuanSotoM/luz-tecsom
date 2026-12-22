# Guía de usuario

## Primera vez

Al abrir la aplicación aparece esta ventana:

<img src="imagenes/registro.png" width="380" alt="Ventana de registro: dispositivo, clave, nombre y color">

1. Elige la luz. Si no aparece, escribe su dirección; suele funcionar `luz.local`.
2. Escribe la **clave del dispositivo**. Pídela a tu equipo. Si la luz es nueva, la que escribas será la suya: compártela.
3. Pon tu nombre y elige tu color.
4. Pulsa **Conectar** y cierra la ventana. La aplicación sigue en la barra de menús (macOS) o junto al reloj (Windows y Linux).

En macOS, si pregunta por la **red local**, acepta: sin ese permiso no puede hablar con la luz.

## El icono

![Iconos sobre barra clara y oscura: libre, en junta, sin confirmar y sin conexión](imagenes/iconos.png)

De izquierda a derecha: todos libres · una persona en junta, con su color · varias en junta · no se puede confirmar (arco con un punto) · sin conexión (arco vacío). El color es el mismo que el de la luz; pasa el cursor por encima para ver el estado escrito.

Al pulsarlo ves el estado de la oficina, el tuyo y el de cada persona. El punto hueco indica que está desconectada.

## Configuración

<img src="imagenes/configuracion.png" width="380" alt="Ventana de configuración">

Los cambios se guardan solos en la luz. Los de **Toda la oficina** cambian para todas las personas. Si algo no se pudo guardar, lo dice y vuelve al valor anterior.

## Qué cuenta como junta

Que cualquier programa use tu cámara o tu micrófono durante más de 3 segundos. Al terminar, tarda 8 segundos en volver a Libre.

- Silenciarte dentro de la llamada normalmente no cambia nada: el programa sigue usando el micrófono.
- Si solo escuchas, sin cámara ni micrófono, aparecerás como Libre.

La aplicación no graba, no escucha y no sabe con quién hablas. A la luz solo le dice «libre», «en junta» o «desconocido». En tu computadora guarda un historial con la hora y el programa que usó la cámara o el micrófono, por si hay que revisar una falla; nadie más lo ve.

## Problemas frecuentes

| Qué pasa | Qué hacer |
|---|---|
| «Sin conexión con el dispositivo» | Comprueba que estás en la misma red Wi-Fi y que la luz tiene corriente. Se reconecta sola. En macOS revisa *Ajustes → Privacidad y seguridad → Red local* |
| No encuentra la luz | Escribe `luz.local` o su IP. Algunas redes de invitados no dejan que los equipos se vean entre sí |
| «Este equipo no está registrado» | Te eliminaron o la luz se borró. *Configuración → Cambiar de dispositivo…* y regístrate otra vez |
| «Versiones incompatibles» | El mensaje indica si hay que actualizar la aplicación o la luz |
| «Ya hay 10 equipos conectados» | Es el máximo. Se reintenta cada minuto |
| No cambia al entrar a una junta | Envía a quien te da soporte el archivo `registro.log` y la hora aproximada: [dónde está](instalacion.md#archivos-y-diagnóstico) |
| Siempre apareces en junta | Algún programa mantiene abierto el micrófono o la cámara. Ver [cómo comprobarlo](deteccion.md) |
| Olvidaron la clave | Hace falta conectar la luz por USB: ver la [API del equipo](../firmware/docs/API.md#autenticación) |
| La luz no coincide con el icono | El menú avisa si está en modo manual. Termina solo |
| La luz no responde a la app anterior | La versión 1.x (Electron) ya no la controla. Instala esta |

Para quitar a alguien que ya no usa la luz: abre `http://luz.local`, entra con la clave y pulsa *Eliminar* junto a su nombre.
