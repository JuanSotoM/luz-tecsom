#!/bin/sh
# Instala Luzly para el usuario actual, sin permisos de administrador.
#   ./instalar.sh            instala o actualiza
#   ./instalar.sh --quitar   desinstala (conserva la configuración)
set -eu
cd "$(dirname "$0")"
DATOS=${XDG_DATA_HOME:-$HOME/.local/share}
CONF=${XDG_CONFIG_HOME:-$HOME/.config}
BIN=$HOME/.local/bin
if [ "${1:-}" = "--quitar" ]; then
	rm -f "$BIN/luzly" "$DATOS/applications/luzly.desktop" \
		"$DATOS/icons/hicolor/256x256/apps/luzly.png" "$CONF/autostart/luzly.desktop"
	echo "Desinstalado. La configuración sigue en $CONF/luzly"
	exit 0
fi
mkdir -p "$BIN" "$DATOS/applications" "$DATOS/icons/hicolor/256x256/apps"
# Copiar y renombrar permite actualizar mientras la aplicación está abierta.
cp luzly "$BIN/luzly.nuevo"
chmod 755 "$BIN/luzly.nuevo"
mv "$BIN/luzly.nuevo" "$BIN/luzly"
ICONO=$DATOS/icons/hicolor/256x256/apps/luzly.png
cp luzly.png "$ICONO"
# GNOME no nota los iconos nuevos si no cambia la fecha de la carpeta del tema; con la ruta
# completa en el acceso, ni siquiera depende de eso.
touch "$DATOS/icons/hicolor"
sed -e "s|^Exec=.*|Exec=\"$BIN/luzly\"|" -e "s|^Icon=.*|Icon=$ICONO|" luzly.desktop > "$DATOS/applications/luzly.desktop"
echo "Instalado. Ábrelo desde el menú de aplicaciones o con: $BIN/luzly"
