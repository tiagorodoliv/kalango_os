#!/bin/sh
# Compila o núcleo em Rust (link/ffi) para o Android e o põe no projeto.
# Uso: app/nativo.sh [ABI...]   (padrão: arm64-v8a; também armeabi-v7a e x86_64)
set -eu
APP=$(cd "$(dirname "$0")" && pwd)
SDK=${ANDROID_HOME:-$HOME/Android/Sdk}
NDK=$(ls -d "$SDK"/ndk/* | sort -V | tail -n 1)
BIN="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin"
API=29 # o mesmo minSdk do android/app/build.gradle.kts
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
[ $# -gt 0 ] || set -- arm64-v8a

for abi in "$@"; do
	case $abi in
	arm64-v8a) alvo=aarch64-linux-android clang=aarch64-linux-android ;;
	armeabi-v7a) alvo=armv7-linux-androideabi clang=armv7a-linux-androideabi ;;
	x86_64) alvo=x86_64-linux-android clang=x86_64-linux-android ;;
	*) echo "ABI desconhecida: $abi" >&2; exit 1 ;;
	esac
	var=$(echo "CARGO_TARGET_${alvo}_LINKER" | tr 'a-z-' 'A-Z_')
	env "$var=$BIN/$clang$API-clang" \
		cargo build --manifest-path "$APP/../link/Cargo.toml" -p kalango-link-ffi --release --locked --target "$alvo"
	install -D -m 0644 "$APP/../link/target/$alvo/release/libkalango_link_ffi.so" \
		"$APP/android/app/src/main/jniLibs/$abi/libkalango_link_ffi.so"
done
