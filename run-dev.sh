#!/bin/sh
# Ejecuta Winc desde el código fuente compilado.
# No toca ni sobrescribe el binario instalado en tu sistema.
#
# Uso:
#   ./run-dev.sh               # abre el directorio actual
#   ./run-dev.sh README.md     # abre un archivo
set -eu

cd "$(dirname "$0")" || exit 1

if [ ! -x "./target/debug/winc" ]; then
    echo "El binario de desarrollo no existe. Compíla primero:" >&2
    echo "  cargo build --bin winc" >&2
    exit 1
fi

exec ./target/debug/winc "$@"
