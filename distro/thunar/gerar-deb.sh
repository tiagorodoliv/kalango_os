#!/bin/sh
# Pacotes do Thunar do Debian 13 com os patches do KalangOS (distro/thunar/*.patch).
#
# kalango-locais-de-mola.patch: no painel lateral (Locais), parado 1 s sobre um
# local durante um arraste, ele abre na janela e o arraste continua na área
# principal (que já abre as pastas com o mesmo tempo), como as pastas "de mola"
# do macOS. Sem ele, o arquivo só podia ir para o próprio local, sem entrar nas
# pastas dele. Versão = a do Debian + "+kalangoN": maior que a do Debian, então
# o apt dos sistemas instalados troca sozinho (se o Debian publicar outra
# atualização do Thunar, a dele ganha: gere de novo em cima dela).
#
# Uso:  distro/thunar/gerar-deb.sh     (pede sudo; usa o builder do build.sh)
# Sai:  distro/out/thunar/*.deb (thunar, thunar-data, libthunarx-3-0,
#       gir1.2-thunarx-3.0 e libthunarx-3-dev, todos com a mesma versão: quem
#       tem um deles instalado não fica com o apt travado). Publique os cinco
#       no apt; a ISO leva os três primeiros (build.sh).
#
# Não rode junto com o build.sh: os dois usam o mesmo builder. Mudou um patch
# ou a versão do Debian? Suba o KALANGO_THUNAR_REV abaixo.
set -eu

# Versão do Debian que recebe os patches e revisão dos nossos patches.
DEBIAN_VERSAO=4.20.2-1+deb13u1
KALANGO_THUNAR_REV=1
VERSAO="${DEBIAN_VERSAO}+kalango${KALANGO_THUNAR_REV}"

DISTRO=$(cd "$(dirname "$0")/.." && pwd)
BUILDER="$DISTRO/.cache/builder"
OUT="$DISTRO/out/thunar"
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

rm -rf "$BUILDER/work/thunar"
mkdir -p "$BUILDER/work/thunar/patches"
cp "$DISTRO"/thunar/*.patch "$BUILDER/work/thunar/patches/"

echo ">> Compilando thunar $VERSAO no builder"
env -i HOME=/root LANG=C.UTF-8 TERM="${TERM:-xterm}" \
	PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
	MIRROR="$MIRROR" DEBIAN_VERSAO="$DEBIAN_VERSAO" VERSAO="$VERSAO" \
	chroot "$BUILDER" /bin/sh -ec '
		# Fontes do Debian (o builder só tem os binários). O Thunar do trixie
		# vem da atualização de segurança/ponto (trixie-updates/security).
		cat >/etc/apt/sources.list.d/kalango-fontes.list <<FONTES
deb-src $MIRROR trixie main
deb-src $MIRROR trixie-updates main
deb-src http://security.debian.org/debian-security trixie-security main
FONTES
		apt-get update -qq
		DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
			dpkg-dev devscripts equivs fakeroot quilt >/dev/null
		cd /work/thunar
		apt-get source -qq "thunar=$DEBIAN_VERSAO"
		DEBIAN_FRONTEND=noninteractive apt-get build-dep -y -qq "thunar=$DEBIAN_VERSAO" >/dev/null
		cd thunar-*/
		# Os patches entram pelo quilt, como os do próprio Debian.
		mkdir -p debian/patches
		touch debian/patches/series
		for p in ../patches/*.patch; do
			cp "$p" debian/patches/
			echo "$(basename "$p")" >>debian/patches/series
		done
		QUILT_PATCHES=debian/patches quilt push -a -q
		DEBEMAIL="repo@kalangos.org" DEBFULLNAME="KalangOS" \
			dch --newversion "$VERSAO" --distribution trixie --force-distribution \
			"Patches do KalangOS: local do painel lateral abre ao parar sobre ele durante um arraste."
		DEB_BUILD_OPTIONS="noddebs nocheck" dpkg-buildpackage -b -us -uc -j"$(nproc)"
	'

V=$(echo "$VERSAO" | sed 's/^[0-9]*://')
rm -rf "$OUT"
mkdir -p "$OUT"
cp "$BUILDER"/work/thunar/*_"${V}"_*.deb "$OUT/"
chown -R "$OWNER" "$OUT"
echo ">> Pronto:"
ls -1 "$OUT"
