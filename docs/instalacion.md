# Instalación

Antes: la luz necesita el [firmware 0.4.0 o posterior](firmware.md), y hay que salir de la aplicación anterior (Luz Tecsom 1.x, Electron) y desactivar su inicio automático. Luzly es una aplicación distinta: no la reemplaza ni usa sus datos, así que bórrala a mano.

Los instaladores los genera el flujo *Publicar* de GitHub Actions al subir una etiqueta `escritorio-v…`, como borrador de versión.

## macOS

Requiere macOS 11. El `.dmg` sirve para Apple Silicon e Intel. Abre el archivo y arrastra Luzly a *Aplicaciones*.

**Permisos.** No pide cámara ni micrófono. Desde macOS 15 pide acceso a la **red local**.

**Firma.** Sin un certificado *Developer ID*, la aplicación se firma ad hoc y macOS la bloquea al descargarla en otra computadora. Opciones:

- Cada persona la autoriza una vez en *Ajustes → Privacidad y seguridad → Abrir de todos modos*.
- Firmar y notarizar, con una cuenta de Apple Developer:

  ```bash
  FIRMA="Developer ID Application: …" PERFIL_NOTARIA=mi-perfil desktop/empaquetado/macos/empaquetar.sh
  ```

  El perfil se crea una vez con `xcrun notarytool store-credentials`. No guardes certificados en el repositorio.

Desinstalar: desactiva *Iniciar automáticamente*, elige *Salir* y borra la aplicación y `~/Library/Application Support/Luzly`.

## Windows

Requiere Windows 10 1903 o posterior, 64 bits. Ejecuta `luzly-…-windows-x64.exe`; instala solo para tu usuario, sin permisos de administrador. Como no está firmado, SmartScreen puede avisar: *Más información → Ejecutar de todas formas*.

Windows 11 oculta los iconos nuevos: arrástralo desde la flecha junto al reloj para verlo siempre.

Desinstalar: *Configuración → Aplicaciones*. La configuración queda en `%APPDATA%\Luzly`.

## Linux

```bash
tar xzf luzly-*-linux-x86_64.tar.gz
```

```bash
cd luzly-*/ && ./instalar.sh
```

Instala en `~/.local`, sin administrador. `./instalar.sh --quitar` desinstala.

**Requisitos.** Solo enlaza con la biblioteca C del sistema (glibc 2.35 o posterior en los binarios publicados). En ejecución necesita D-Bus, PulseAudio o PipeWire con `pipewire-pulse`, y OpenGL para la ventana.

**Bandeja.** Usa StatusNotifierItem:

| Escritorio | Icono |
|---|---|
| KDE Plasma, Cinnamon, XFCE, LXQt | Incluido (en algunos, añadiendo el applet de bandeja) |
| GNOME en Ubuntu | Incluido (extensión AppIndicator de serie) |
| GNOME en Fedora, Debian y otras | Requiere la extensión *AppIndicator and KStatusNotifierItem Support* |
| Sway y similares | Requiere una barra con bandeja, como Waybar |

Sin bandeja, la aplicación funciona y reporta, pero no hay icono ni menú. Esta tabla viene de la documentación de cada entorno; solo se ha probado GNOME en Ubuntu 24.04.

## Equipos sin aceleración gráfica

La ventana de configuración necesita OpenGL 2. Sin él (algunas máquinas virtuales y sesiones de escritorio remoto) no se abre: el menú lo dice y la aplicación sigue funcionando, pero el primer registro exige abrirla. En Windows, hazlo en la sesión local.

## Compilar desde el código

Rust 1.95 o posterior, sin más dependencias:

```bash
cd desktop && cargo build --release
```

Paquetes: `empaquetado/macos/empaquetar.sh`, `empaquetado/linux/empaquetar.sh`, `empaquetado/windows/luzly.iss`. `ARQUITECTURAS=aarch64` limita el de macOS a Apple Silicon.

## Archivos y diagnóstico

En la carpeta de datos (macOS: `~/Library/Application Support/Luzly`; Linux: `~/.config/luzly`; Windows: la indicada arriba):

- `ajustes.json`: identidad y dispositivo. Contiene tu token: no lo compartas ni lo copies a otra computadora.
- `registro.log`: registro local, con la conexión y [lo que detecta](deteccion.md#historial-para-diagnosticar), incluido el programa. No se envía a ningún sitio. Con `LUZLY_DEPURAR=1` es más detallado.
