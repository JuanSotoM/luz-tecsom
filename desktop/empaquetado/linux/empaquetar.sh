#!/bin/sh
# Crea dist/luzly-<versión>-linux-<arquitectura>.tar.gz
set -eu
cd "$(dirname "$0")/../.."
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
cargo build --release --locked
NOMBRE=luzly-$VERSION-linux-$(uname -m)
rm -rf "dist/$NOMBRE" && mkdir -p "dist/$NOMBRE"
cp "${CARGO_TARGET_DIR:-target}/release/luzly" empaquetado/linux/luzly.desktop \
	empaquetado/linux/instalar.sh "dist/$NOMBRE/"
cp empaquetado/iconos/luzly-256.png "dist/$NOMBRE/luzly.png"
tar -C dist -czf "dist/$NOMBRE.tar.gz" "$NOMBRE"
ls -lh "dist/$NOMBRE.tar.gz"
