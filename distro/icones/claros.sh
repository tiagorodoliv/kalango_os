#!/bin/sh
# Variantes claras dos temas de ícones do KalangOS, para o tema Claro da
# Aparência: as variantes escuras desenham os ícones de ação, da barra lateral
# e dos painéis em cinza-claro, que somem no fundo branco (Thunar).
#
# - Flat-Remix-Blue-Light: só "actions" e "panel" próprios; o resto são
#   atalhos para o Flat-Remix-Blue-Dark (que a ISO instala), ~5 MB;
# - Kalango-<Cor>-Claro, Kalango-Colloid-<Cor>-Claro, Kalango-Fluent-<Cor>-Claro:
#   as pastas na cor de destaque do tema escuro (atalho para "places" dele)
#   herdando da base clara (Flat-Remix-Blue-Light, Colloid-Light, Fluent-<cor>);
# - o botão de menu do Thunar nos Kalango-Colloid-* (claros e escuros), ver
#   menu_colloid.
#
# Vão no pacote kalango-shell (distro/pacotes/gerar-deb.sh), para chegar pelo
# apt a quem já instalou. O shell troca para a variante "-Claro" no tema Claro
# (src/settings/appearance.rs, icon_theme_name).
#
# Uso: distro/icones/claros.sh <pasta_icons_de_destino> <pasta_de_cache>
# O pacote do Flat Remix é o mesmo do flat-remix.sh (versão e SHA-256 lidos de lá).
set -eu

DESTINO=$1
CACHE=$2
AQUI=$(cd "$(dirname "$0")" && pwd)
VERSAO=$(sed -n 's/^VERSAO=//p' "$AQUI/flat-remix.sh")
SHA256=$(sed -n 's/^SHA256=//p' "$AQUI/flat-remix.sh")
URL="https://github.com/daniruiz/flat-remix/archive/refs/tags/$VERSAO.tar.gz"
PACOTE="$CACHE/flat-remix-$VERSAO.tar.gz"

mkdir -p "$CACHE" "$DESTINO"
if ! echo "$SHA256  $PACOTE" | sha256sum -c --status 2>/dev/null; then
	echo ">> Baixando o Flat Remix $VERSAO" >&2
	if command -v curl >/dev/null 2>&1; then
		curl -fsSL -o "$PACOTE.part" "$URL"
	else
		wget -q -O "$PACOTE.part" "$URL"
	fi
	echo "$SHA256  $PACOTE.part" | sha256sum -c --status || {
		echo "Flat Remix: SHA-256 não confere" >&2
		rm -f "$PACOTE.part"
		exit 1
	}
	mv "$PACOTE.part" "$PACOTE"
fi

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
tar xzf "$PACOTE" -C "$TMP" "flat-remix-$VERSAO/Flat-Remix-Blue-Light" "flat-remix-$VERSAO/LICENSE"
rm -rf "${DESTINO:?}/Flat-Remix-Blue-Light"
mv "$TMP/flat-remix-$VERSAO/Flat-Remix-Blue-Light" "$DESTINO/"
cp "$TMP/flat-remix-$VERSAO/LICENSE" "$DESTINO/Flat-Remix-Blue-Light/LICENSE"

# tema_claro <nome> <nome_exibido> <herda> <tema_escuro_com_places>
tema_claro() {
	tema="$DESTINO/$1"
	rm -rf "$tema"
	mkdir -p "$tema"
	ln -s "../$4/places" "$tema/places"
	cat >"$tema/index.theme" <<-EOF
	[Icon Theme]
	Name=$2
	Comment=Ícones do KalangOS para o tema claro, com as pastas na cor de destaque
	Inherits=$3,Adwaita,hicolor
	Example=folder
	Directories=places/scalable

	[places/scalable]
	Context=Places
	Size=512
	MinSize=8
	MaxSize=512
	Type=Scalable
	EOF
}

# Colloid: o open-menu-symbolic de 24 px sai do actions@2x/32, que é um atalho
# para o open-menu colorido (quadrado cheio com três pontos vazados); o GTK o
# pinta todo na cor do texto e o botão de menu do Thunar vira um quadrado
# sólido (preto no claro, branco no escuro). Os temas Kalango-Colloid-* (claros
# e escuros, que já listam actions/symbolic) ganham os três pontos do 16 px.
menu_colloid() {
	mkdir -p "$1/actions/symbolic"
	cat >"$1/actions/symbolic/open-menu-symbolic.svg" <<-'EOF'
	<svg width="16" height="16" version="1.1" xmlns="http://www.w3.org/2000/svg">
	 <circle cx="3" cy="8" r="1" fill="#363636"/>
	 <circle cx="8" cy="8" r="1" fill="#363636"/>
	 <circle cx="13" cy="8" r="1" fill="#363636"/>
	</svg>
	EOF
}

for par in Ciano:teal Roxo:purple Azul: Verde:green Ambar:yellow Rosa:pink; do
	cor=${par%%:*}
	sufixo=${par#*:}
	tema_claro "Kalango-$cor-Claro" "Kalango $cor Claro" Flat-Remix-Blue-Light "Kalango-$cor"
	tema_claro "Kalango-Colloid-$cor-Claro" "Kalango Colloid $cor Claro" Colloid-Light "Kalango-Colloid-$cor"
	sed -i 's|^Directories=places/scalable$|Directories=places/scalable,actions/symbolic|' \
		"$DESTINO/Kalango-Colloid-$cor-Claro/index.theme"
	printf '\n[actions/symbolic]\nContext=Actions\nSize=16\nMinSize=8\nMaxSize=512\nType=Scalable\n' \
		>>"$DESTINO/Kalango-Colloid-$cor-Claro/index.theme"
	menu_colloid "$DESTINO/Kalango-Colloid-$cor-Claro"
	menu_colloid "$DESTINO/Kalango-Colloid-$cor"
	tema_claro "Kalango-Fluent-$cor-Claro" "Kalango Fluent $cor Claro" "Fluent${sufixo:+-$sufixo}" "Kalango-Fluent-$cor"
done
echo ">> Ícones claros em $DESTINO (Flat-Remix-Blue-Light e Kalango-*-Claro)" >&2
