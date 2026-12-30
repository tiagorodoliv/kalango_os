#!/bin/sh
# Pacote labwc do Debian 13 com os patches do KalangOS (distro/labwc/*.patch).
#
# O labwc do trixie (0.8.3-1) não avisa ninguém quando uma janela é encaixada
# arrastando; o kalango-snap-hook.patch faz ele rodar o $LABWC_SNAP_HOOK
# (exportado pelo kalango-session) para o shell mostrar as outras janelas no
# lado livre (src/shell/snap_assist.rs). O kalango-axis-source.patch impede que
# rolagens de origens diferentes no mesmo quadro derrubem a sessão. Versão = a do Debian + "+kalangoN":
# maior que a do Debian, então o apt dos sistemas instalados troca sozinho.
#
# Uso:  distro/labwc/gerar-deb.sh     (pede sudo; usa o builder do build.sh)
# Sai:  distro/out/labwc_<versão>_amd64.deb, para publicar no apt
#       (distro/repo/publicar.sh) e para a ISO (o build.sh o põe na ISO).
#
# Não rode junto com o build.sh: os dois usam o mesmo builder. Mudou um patch
# ou a versão do Debian? Suba o KALANGO_LABWC_REV abaixo.
set -eu

# Versão do Debian que recebe os patches e revisão dos nossos patches.
DEBIAN_VERSAO=0.8.3-1
KALANGO_LABWC_REV=2
VERSAO="${DEBIAN_VERSAO}+kalango${KALANGO_LABWC_REV}"

DISTRO=$(cd "$(dirname "$0")/.." && pwd)
BUILDER="$DISTRO/.cache/builder"
OUT="$DISTRO/out"
MIRROR="${KALANGO_MIRROR:-http://deb.debian.org/debian/}"

if [ "$(id -u)" -ne 0 ]; then
	exec sudo KALANGO_MIRROR="${KALANGO_MIRROR:-}" "$0" "$@"
fi
[ -f "$BUILDER/.pronto" ] || {
	echo "O builder ainda não existe: rode distro/build.sh uma vez antes." >&2
	exit 1
}
OWNER="${SUDO_UID:-0}:${SUDO_GID:-0}"

# Monta /proc, /sys e /dev só se ainda não estão montados, e desmonta ao sair
# só o que montou aqui (o build.sh pode estar com eles montados).
MONTADOS=""
montar() {
	mountpoint -q "$BUILDER/$1" && return 0
	mount --rbind "/$1" "$BUILDER/$1"
	mount --make-rslave "$BUILDER/$1"
	MONTADOS="$MONTADOS $1"
}
desmontar() {
	for d in $MONTADOS; do
		umount -R -l "$BUILDER/$d" || true
	done
}
trap desmontar EXIT INT TERM
montar proc
montar sys
montar dev
cp -L /etc/resolv.conf "$BUILDER/etc/resolv.conf"

rm -rf "$BUILDER/work/labwc"
mkdir -p "$BUILDER/work/labwc/patches"
cp "$DISTRO"/labwc/*.patch "$BUILDER/work/labwc/patches/"

echo ">> Compilando labwc $VERSAO no builder"
env -i HOME=/root LANG=C.UTF-8 TERM="${TERM:-xterm}" \
	PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
	MIRROR="$MIRROR" DEBIAN_VERSAO="$DEBIAN_VERSAO" VERSAO="$VERSAO" \
	chroot "$BUILDER" /bin/sh -ec '
		# Fontes do Debian (o builder só tem os binários).
		echo "deb-src $MIRROR trixie main" >/etc/apt/sources.list.d/kalango-fontes.list
		apt-get update -qq
		DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
			dpkg-dev devscripts equivs fakeroot quilt >/dev/null
		cd /work/labwc
		apt-get source -qq "labwc=$DEBIAN_VERSAO"
		DEBIAN_FRONTEND=noninteractive apt-get build-dep -y -qq "labwc=$DEBIAN_VERSAO" >/dev/null
		cd labwc-*/
		# Os patches entram pelo quilt, como os do próprio Debian.
		mkdir -p debian/patches
		for p in ../patches/*.patch; do
			cp "$p" debian/patches/
			echo "$(basename "$p")" >>debian/patches/series
		done
		QUILT_PATCHES=debian/patches quilt push -a -q
		DEBEMAIL="repo@kalangos.org" DEBFULLNAME="KalangOS" \
			dch --newversion "$VERSAO" --distribution trixie --force-distribution \
			"Patches do KalangOS: \$LABWC_SNAP_HOOK depois de encaixar uma janela arrastando; rolagem de origens misturadas não derruba mais a sessão."
		DEB_BUILD_OPTIONS="noddebs nocheck" dpkg-buildpackage -b -us -uc -j"$(nproc)"
	'

mkdir -p "$OUT"
rm -f "$OUT"/labwc_*.deb
cp "$BUILDER/work/labwc/labwc_${VERSAO}_amd64.deb" "$OUT/"
chown "$OWNER" "$OUT" "$OUT/labwc_${VERSAO}_amd64.deb"
echo ">> Pronto: $OUT/labwc_${VERSAO}_amd64.deb"
