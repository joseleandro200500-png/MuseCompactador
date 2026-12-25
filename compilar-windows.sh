#!/usr/bin/env bash
# Cross-compile MuseCompactador.exe (Windows x64, MSVC) a partir do Linux.
# Precisa de: rustup, clang, lld e cargo-xwin. Mesmo metodo dos outros
# programas do Leandro. O .exe e universal (x86-64-v2): roda no PC de
# casa e no da empresa.
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:/usr/lib/llvm-23/bin:$PATH"
export RC="${RC:-llvm-rc}"
rustup target add x86_64-pc-windows-msvc
cargo xwin build --release -p muse-compactador --target x86_64-pc-windows-msvc
cp target/x86_64-pc-windows-msvc/release/MuseCompactador.exe ./MuseCompactador.exe
echo "Pronto: ./MuseCompactador.exe"

# Instalador completo (embute o MuseCompactador.exe recém-compilado).
cargo xwin build --release -p muse-compactador-instalador --target x86_64-pc-windows-msvc
cp target/x86_64-pc-windows-msvc/release/MuseCompactador-Instalador.exe ./MuseCompactador-Instalador.exe
echo "Pronto: ./MuseCompactador-Instalador.exe"
