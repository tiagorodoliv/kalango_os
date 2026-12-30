#!/bin/sh
# Monta o pacote kalango-shell (.deb) para a ISO e para as atualizações (OTA).
#
# O pacote leva o binário do shell e os scripts do sistema que mudam junto com
# ele (/usr/local/bin, /usr/local/sbin, /usr/local/lib/kalango e o hook de
# suspensão kalango-radios), copiados de distro/config/includes.chroot. Assim o
# dpkg é dono desses arquivos e uma versão nova no repositório apt os troca
# pela página Atualizações. Os arquivos de /etc continuam só na ISO
# (exceto a escolha dos portais, conffile).
#
# O terminal também vai no pacote, para quem só atualiza pelo apt (instalado
# por uma ISO antiga): os temas do foot (/usr/share/kalango/terminal) e o
# ~/.zshrc no estilo do Kali (/usr/share/kalango/zshrc). O postinst põe o
# .zshrc no /etc/skel, deixa o zsh como shell de quem for criado depois e,
# UMA vez por máquina, passa para o zsh quem ainda está no bash (quem voltar
# para o bash depois não é forçado de novo). Também liga o PAM do KalangOS
# (pam-kalango.sh: senhas de qualquer tamanho e PIN) e o desfaz no prerm.
#
# Uso: distro/pacotes/gerar-deb.sh BINARIO PASTA_DE_SAIDA
#   BINARIO: o kalango-shell compilado contra o trixie (build.sh, testar-vm.sh)
#   KALANGO_REVISAO=N: revisão do pacote (padrão 1) → versão <Cargo.toml>-N
# Também leva as políticas do polkit (org.kalango.*) e o limite de 5 s para o
# xdg-document-portal parar ao sair (antes a tela ficava 90 s parada).
#
# O preinst guarda o binário em uso em /var/lib/kalango/shell-anterior, para o
# supervisor (kalango-shell-sessao) voltar a ele se a versão nova não abrir; o
# postinst põe o supervisor no autostart do labwc e não pede mais para reiniciar.
#
# Saída: PASTA_DE_SAIDA/kalango-shell_<versão>_amd64.deb
set -eu

BIN=${1:?binário do kalango-shell}
SAIDA=${2:?pasta de saída}
DISTRO=$(cd "$(dirname "$0")/.." && pwd)
ROOT=$(dirname "$DISTRO")
INC="$DISTRO/config/includes.chroot"
VERSAO=$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)-${KALANGO_REVISAO:-1}

# Novidades da versão (distro/pacotes/novidades) na descrição do pacote, em
# parágrafos "Novidades:" e "What's new:" com uma linha " - texto" cada; a
# página Atualizações as lê pelo apt-cache antes de instalar.
novidades() {
	arq="$DISTRO/pacotes/novidades"
	[ -f "$arq" ] || return 0
	for lingua in pt en; do
		itens=$(sed -n "/^\[$lingua\]/,/^\[/{/^\[/d;/^#/d;/^[[:space:]]*\$/d;s/^/ - /;p}" "$arq")
		[ -n "$itens" ] || continue
		echo " ."
		if [ "$lingua" = pt ]; then echo " Novidades:"; else echo " What's new:"; fi
		echo "$itens"
	done
}

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
P="$TMP/pkg"

install -D -m 0755 "$BIN" "$P/usr/local/bin/kalango-shell"
for d in usr/local/bin usr/local/sbin usr/local/lib/kalango; do
	[ -d "$INC/$d" ] || continue
	mkdir -p "$P/$d"
	for f in "$INC/$d"/*; do
		[ -f "$f" ] || continue
		case "$(basename "$f")" in .gitkeep) continue ;; esac
		cp -p "$f" "$P/$d/"
	done
done
install -D -m 0755 "$INC/usr/lib/systemd/system-sleep/kalango-radios" "$P/usr/lib/systemd/system-sleep/kalango-radios"
# Papéis de parede em JPEG (fotos do Sertão e da Chapada): no pacote próprio
# kalango-papeis-de-parede (gerar-deb-papeis.sh), do qual este depende. Os
# desenhados (PNG) vêm só na ISO.
# Firewall: liga o ufw na primeira vez (kalango-firewall iniciar).
install -D -m 0644 "$INC/usr/lib/systemd/system/kalango-firewall.service" \
	"$P/usr/lib/systemd/system/kalango-firewall.service"
# Políticas do polkit dos scripts acima (kalango-integridade, -atualizar...):
# quem só atualiza pelo apt também recebe as novas.
mkdir -p "$P/usr/share/polkit-1/actions"
cp -p "$INC/usr/share/polkit-1/actions/"org.kalango.*.policy "$P/usr/share/polkit-1/actions/"
# Regras do polkit (fuso e NTP sem senha para administradores: data-hora).
mkdir -p "$P/usr/share/polkit-1/rules.d"
cp -p "$INC/usr/share/polkit-1/rules.d/"50-kalango-*.rules "$P/usr/share/polkit-1/rules.d/"
# Captura de tela no menu de apps ("Todos os apps"; tecla Print).
install -D -m 0644 "$INC/usr/share/applications/kalango-captura.desktop" \
	"$P/usr/share/applications/kalango-captura.desktop"
# Servidor de notificações aberto pelo D-Bus quando um app notifica antes da
# área de trabalho (ou depois de o servidor cair).
install -D -m 0644 "$INC/usr/share/dbus-1/services/org.kalango.Notificacoes.service" \
	"$P/usr/share/dbus-1/services/org.kalango.Notificacoes.service"
# Sem áudio na tela de login: o PipeWire do _greetd tomava a placa de som da
# sessão no boot (saída analógica sumia).
for u in pipewire.socket pipewire.service pipewire-pulse.socket pipewire-pulse.service \
	wireplumber.service filter-chain.service; do
	install -D -m 0644 "$INC/usr/lib/systemd/user/$u.d/50-kalango-sem-som-no-login.conf" \
		"$P/usr/lib/systemd/user/$u.d/50-kalango-sem-som-no-login.conf"
done
# Sair/reiniciar sem esperar 90 s pelo portal de documentos do Flatpak.
install -D -m 0644 "$INC/usr/lib/systemd/user/xdg-document-portal.service.d/50-kalango.conf" \
	"$P/usr/lib/systemd/user/xdg-document-portal.service.d/50-kalango.conf"
# Terminal: temas do foot e o .zshrc do Kali (o /etc/skel é do postinst, para
# não virar conffile nem brigar com a cópia que a ISO já deixa lá).
mkdir -p "$P/usr/share/kalango/terminal" "$P/usr/share/kalango/avatares"
# Avatares padrão da foto da conta (fotos de assets/avatares/fotos.py, com os
# créditos, e o da marca de assets/avatares/gerar.py).
cp -p "$INC/usr/share/kalango/avatares/"*.png "$INC/usr/share/kalango/avatares/"*.jpg \
	"$INC/usr/share/kalango/avatares/CREDITOS.txt" "$P/usr/share/kalango/avatares/"
cp -p "$INC/usr/share/kalango/terminal/"*.ini "$P/usr/share/kalango/terminal/"
install -D -m 0644 "$INC/etc/skel/.zshrc" "$P/usr/share/kalango/zshrc"
install -D -m 0644 "$INC/usr/share/kalango/terminal-cores.sh" "$P/usr/share/kalango/terminal-cores.sh"
# Temas GTK 3 (escuro e claro, com as regras comuns): o shell troca entre eles
# conforme o tema da Aparência.
for t in Kalango Kalango-Claro; do
	install -D -m 0644 "$INC/usr/share/themes/$t/index.theme" "$P/usr/share/themes/$t/index.theme"
	mkdir -p "$P/usr/share/themes/$t/gtk-3.0"
	cp -p "$INC/usr/share/themes/$t/gtk-3.0/"*.css "$P/usr/share/themes/$t/gtk-3.0/"
done
# Ícones claros (Flat-Remix-Blue-Light e Kalango-*-Claro) para o tema Claro:
# as variantes escuras somem no fundo branco.
sh "$DISTRO/icones/claros.sh" "$P/usr/share/icons" "$DISTRO/.cache"
# Sem o GNOME (distro/apt/kalango-sem-gnome.pref): o postinst a põe em
# /etc/apt/preferences.d. O Shotwell puxava o gdm3, que tomava a tela de login.
install -D -m 0644 "$DISTRO/apt/kalango-sem-gnome.pref" "$P/usr/share/kalango/apt/kalango-sem-gnome.pref"
# Portais da sessão só pelo GTK: sem isso o xdg-desktop-portal esperava 25 s
# pelo do GNOME a cada login e os apps não abriam nesse tempo.
install -D -m 0644 "$INC/etc/xdg/xdg-desktop-portal/labwc-portals.conf" \
	"$P/etc/xdg/xdg-desktop-portal/labwc-portals.conf"
# Tela de ligar/desligar do KalangOS (Plymouth; imagens de
# assets/plymouth/gerar.py). O postinst a escolhe no lugar da do Debian.
mkdir -p "$P/usr/share/plymouth/themes/kalango"
cp -p "$INC/usr/share/plymouth/themes/kalango/"* "$P/usr/share/plymouth/themes/kalango/"
# Arquivos de áudio no app Música (linhas audio/* do mimeapps.list da ISO): o
# postinst as acrescenta no /etc/xdg/mimeapps.list de quem instalou por uma
# ISO antiga (que só tinha vídeo e abria MP3 num player de vídeo).
install -d "$P/usr/share/kalango"
grep '^audio/' "$INC/etc/xdg/mimeapps.list" >"$P/usr/share/kalango/mimeapps-audio.list"
# Sem escrita para grupo/outros (as cópias do repositório vêm com 775/664).
chmod -R go-w "$P"

mkdir -p "$P/DEBIAN"
cat >"$P/DEBIAN/control" <<CTRL
Package: kalango-shell
Version: $VERSAO
Architecture: amd64
Maintainer: KalangOS <repo@kalangos.org>
Section: x11
Priority: optional
Depends: labwc, libc6, foot, zsh, zsh-autosuggestions, zsh-syntax-highlighting, fonts-droid-fallback, grim, wf-recorder, ffmpeg, wl-clipboard, zenity, avahi-daemon, avahi-utils, ufw, playerctl, brightnessctl, wtype, ptyxis, accountsservice, libglib2.0-bin, systemd-timesyncd | time-daemon, kalango-papeis-de-parede
Recommends: sound-theme-freedesktop, steam-devices, shotwell, celluloid, lollypop, network-manager-pptp, xl2tpd, network-manager-l2tp
Installed-Size: $(du -sk "$P/usr" | cut -f1)
Homepage: https://github.com/tiagorodoliv/kalango_os
Description: Interface do KalangOS (barra, dock, menu e Configurações)
 Shell gráfico do KalangOS em Rust + Slint, com os scripts do sistema que
 acompanham cada versão (sessão, tela de login, bloqueio, energia, usuários,
 impressoras, atualizações e o conserto do Wi-Fi/Bluetooth ao acordar).
$(novidades)
CTRL
# Únicos arquivos do pacote em /etc: o dpkg guarda a mudança feita pelo administrador.
echo /etc/xdg/xdg-desktop-portal/labwc-portals.conf >"$P/DEBIAN/conffiles"
# A sessão aberta continua com o binário antigo até entrar de novo.
cat >"$P/DEBIAN/postinst" <<'POST'
#!/bin/sh
set -e

if [ "$1" = configure ]; then
	# Sem o GNOME: o Shotwell (recomendado acima) puxava o gdm3 pelo portal do
	# GNOME, e o gdm3 virava a tela de login no lugar do greetd. A regra do apt
	# impede que ele volte e que o gnome-shell venha junto; quem já o recebeu
	# fica com ele desligado (abaixo). Sem "Conflicts: gdm3": com ele, o
	# full-upgrade das Atualizações retinha o pacote em vez de tirar o gdm3, e
	# essas máquinas não recebiam mais nenhuma versão (0.1.1-21 e -22).
	install -D -m 0644 /usr/share/kalango/apt/kalango-sem-gnome.pref \
		/etc/apt/preferences.d/kalango-sem-gnome.pref
	# Tela de login de volta para o greetd (o KalangOS), se outra a tomou.
	if [ -f /usr/lib/systemd/system/greetd.service ]; then
		dm=$(readlink -f /etc/systemd/system/display-manager.service 2>/dev/null || true)
		case "$dm" in
		*/greetd.service) ;;
		*)
			rm -f /etc/systemd/system/display-manager.service
			systemctl enable greetd.service >/dev/null 2>&1 ||
				ln -sf /usr/lib/systemd/system/greetd.service /etc/systemd/system/display-manager.service
			[ -d /etc/X11 ] && echo /usr/sbin/greetd >/etc/X11/default-display-manager
			;;
		esac
	fi

	# Arquivos de áudio no app Música: só no mimeapps.list do KalangOS (1ª
	# linha nossa) e só se ainda não tem nenhuma linha audio/ (quem escolheu
	# outro app fica com ele).
	MIME=/etc/xdg/mimeapps.list
	if [ -f "$MIME" ] && [ ! -L "$MIME" ] && head -n 1 "$MIME" | grep -q '^# Apps padrão do KalangOS' &&
		! grep -q '^audio/' "$MIME"; then
		printf '%s\n' '# Música no Lollypop (biblioteca por artista e álbum); sem ele, Rhythmbox ou Celluloid.' >>"$MIME"
		cat /usr/share/kalango/mimeapps-audio.list >>"$MIME"
	fi

	# Senhas de qualquer tamanho e PIN de login/desbloqueio (PAM).
	sh /usr/local/lib/kalango/pam-kalango.sh ligar

	# Aparência de cada conta para a tela de login (cada conta grava os
	# próprios arquivos; ninguém lista a pasta, como a dos PINs).
	install -d -m 1733 /var/lib/kalango/aparencia-login

	ZSHRC=/usr/share/kalango/zshrc
	# /etc/skel/.zshrc: só se não existe ou ainda é um dos nossos (primeira
	# linha "# ~/.zshrc do Kalang..."); um feito pelo administrador fica.
	if [ ! -f /etc/skel/.zshrc ] || head -n 1 /etc/skel/.zshrc | grep -q '^# ~/.zshrc do Kalang'; then
		install -m 0644 "$ZSHRC" /etc/skel/.zshrc
	fi
	# Usuários criados depois (adduser, useradd) já nascem no zsh (como o hook 0140 da ISO).
	if [ -f /etc/adduser.conf ]; then
		sed -i 's|^#\?DSHELL=.*|DSHELL=/bin/zsh|' /etc/adduser.conf
	fi
	if grep -q '^SHELL=' /etc/default/useradd 2>/dev/null; then
		sed -i 's|^SHELL=.*|SHELL=/bin/zsh|' /etc/default/useradd
	else
		echo 'SHELL=/bin/zsh' >>/etc/default/useradd
	fi
	# Seleção do terminal na cor de destaque: quem já tem o .zshrc do KalangOS
	# (1ª linha nossa) ganha a linha que lê o terminal-cores.sh; um .zshrc
	# feito pela pessoa não é tocado.
	getent passwd | while IFS=: read -r _ _ uid _ _ casa _; do
		[ "$uid" -ge 1000 ] && [ "$uid" -lt 60000 ] || continue
		z="$casa/.zshrc"
		[ -f "$z" ] && [ ! -L "$z" ] || continue
		head -n 1 "$z" | grep -q '^# ~/.zshrc do Kalang' || continue
		grep -q 'terminal-cores.sh' "$z" && continue
		printf '\n# Seleção do terminal na cor de destaque (Configurações → Aparência).\n%s\n' \
			'[ -r /usr/share/kalango/terminal-cores.sh ] && . /usr/share/kalango/terminal-cores.sh' >>"$z"
	done
	# Uma vez por máquina: pessoas (UID 1000–59999) ganham o .zshrc que falta e
	# quem está no bash passa para o zsh. A marca impede repetir a troca.
	MARCA=/var/lib/kalango/terminal-zsh
	if [ ! -e "$MARCA" ] && [ -x /bin/zsh ]; then
		getent passwd | while IFS=: read -r nome _ uid gid _ casa shell; do
			[ "$uid" -ge 1000 ] && [ "$uid" -lt 60000 ] || continue
			[ -d "$casa" ] || continue
			if [ ! -e "$casa/.zshrc" ]; then
				install -m 0644 -o "$uid" -g "$gid" "$ZSHRC" "$casa/.zshrc"
			fi
			case "$shell" in
				/bin/bash | /usr/bin/bash) usermod -s /bin/zsh "$nome" ;;
			esac
		done
		mkdir -p "${MARCA%/*}"
		date -Iseconds >"$MARCA"
	fi
fi

if [ "$1" = configure ]; then
	# Repositório no domínio do projeto (2026-11-17): sistemas instalados antes
	# apontavam para kalangos.easysmartcontroll.com, que continua servindo os
	# mesmos arquivos. Só troca a linha URIs do nosso arquivo; um feito à mão
	# com outro endereço fica como está.
	FONTE=/etc/apt/sources.list.d/kalango.sources
	if [ -f "$FONTE" ]; then
		sed -i 's|^URIs: https://kalangos\.easysmartcontroll\.com/apt$|URIs: https://kalangos.org/apt|' "$FONTE"
	fi
	# os-release (protegido do base-files pelo hook 0050): o site novo.
	if [ -f /usr/lib/os-release ]; then
		sed -i 's|^HOME_URL="https://kalangos\.easysmartcontroll\.com/"$|HOME_URL="https://kalangos.org/"|' /usr/lib/os-release
	fi
fi

if [ "$1" = configure ]; then
	# A área de trabalho sob o supervisor (kalango-shell-sessao: reabre se
	# cair, volta para a versão anterior se a nova não abrir). O autostart do
	# labwc é da ISO; só a linha exata do padrão é trocada.
	AUTO=/etc/xdg/labwc/autostart
	if [ -f "$AUTO" ]; then
		sed -i 's|^systemd-cat -t kalango-shell kalango-shell &$|systemd-cat -t kalango-shell kalango-shell-sessao \&|' "$AUTO"
	fi
fi
if [ "$1" = configure ]; then
	# Firewall ligado por padrão (2026-11-18): bloqueia o que chega, libera o
	# que sai. A unidade roda "kalango-firewall iniciar" uma vez por máquina
	# (marca em /var/lib/kalango/firewall-iniciado), liberando antes o que já
	# recebe conexões (SSH...). Na montagem da ISO (sem systemd rodando) só
	# habilita; liga no primeiro boot.
	systemctl enable kalango-firewall.service >/dev/null 2>&1 || true
	if [ -d /run/systemd/system ]; then
		systemctl start kalango-firewall.service || true
	fi
fi

if [ "$1" = configure ] && command -v gtk-update-icon-cache >/dev/null 2>&1; then
	# Índice dos temas de ícones claros (abre as pastas mais rápido)
	# (e dos Kalango-Colloid-* escuros, que ganharam o open-menu-symbolic).
	for tema in /usr/share/icons/Flat-Remix-Blue-Light /usr/share/icons/Kalango-*-Claro /usr/share/icons/Kalango-Colloid-*; do
		[ -d "$tema" ] && gtk-update-icon-cache -q -f -t "$tema" || true
	done
fi

if [ "$1" = configure ] && command -v plymouth-set-default-theme >/dev/null 2>&1; then
	# Tela de ligar/desligar do KalangOS no lugar da do Debian. O tema vai na
	# initramfs: ela só é refeita quando o tema escolhido ou os arquivos dele
	# mudam (marca com o resumo em /var/lib/kalango/plymouth-tema).
	TEMA=/usr/share/plymouth/themes/kalango
	if [ "$(plymouth-set-default-theme 2>/dev/null || true)" != kalango ]; then
		plymouth-set-default-theme kalango || true
	fi
	RESUMO="$(plymouth-set-default-theme 2>/dev/null || true) $(cat "$TEMA"/* | md5sum | cut -d' ' -f1)"
	MARCA=/var/lib/kalango/plymouth-tema
	if [ "$(cat "$MARCA" 2>/dev/null || true)" != "$RESUMO" ] && command -v update-initramfs >/dev/null 2>&1; then
		update-initramfs -u && { mkdir -p "${MARCA%/*}"; echo "$RESUMO" >"$MARCA"; } || true
	fi
fi

# Sem pedido de reiniciar: a área de trabalho percebe a versão nova e oferece
# recarregar a interface sem fechar os apps (src/shell/update.rs).
exit 0
POST
chmod 0755 "$P/DEBIAN/postinst"
# Antes de trocar: guarda o binário em uso como versão anterior, que o
# supervisor (kalango-shell-sessao) usa se a versão nova não abrir.
cat >"$P/DEBIAN/preinst" <<'PRE'
#!/bin/sh
set -e
if [ "$1" = upgrade ] && [ -x /usr/local/bin/kalango-shell ]; then
	ANT=/var/lib/kalango/shell-anterior
	mkdir -p "$ANT"
	cp -p /usr/local/bin/kalango-shell "$ANT/kalango-shell.novo"
	mv "$ANT/kalango-shell.novo" "$ANT/kalango-shell"
	echo "${2:-}" >"$ANT/versao"
fi
exit 0
PRE
chmod 0755 "$P/DEBIAN/preinst"
# Ao remover de vez (purge), apaga a versão anterior guardada.
cat >"$P/DEBIAN/postrm" <<'POSTRM'
#!/bin/sh
set -e
if [ "$1" = purge ]; then
	rm -rf /var/lib/kalango/shell-anterior
fi
if [ "$1" = remove ] || [ "$1" = purge ]; then
	# Índices que o postinst gerou nos temas de ícones claros.
	rm -f /usr/share/icons/Flat-Remix-Blue-Light/icon-theme.cache /usr/share/icons/Kalango-*-Claro/icon-theme.cache
	# Tela de ligar/desligar de volta à do Debian (o tema saiu com o pacote).
	if [ "$(plymouth-set-default-theme 2>/dev/null || true)" = kalango ]; then
		plymouth-set-default-theme --reset || true
		update-initramfs -u || true
	fi
	rm -f /var/lib/kalango/plymouth-tema
fi
exit 0
POSTRM
chmod 0755 "$P/DEBIAN/postrm"
# Ao remover o pacote, o PAM volta ao do Debian (o script ainda existe no prerm).
cat >"$P/DEBIAN/prerm" <<'PRERM'
#!/bin/sh
set -e
if [ "$1" = remove ] && [ -x /usr/local/lib/kalango/pam-kalango.sh ]; then
	sh /usr/local/lib/kalango/pam-kalango.sh desligar
fi
exit 0
PRERM
chmod 0755 "$P/DEBIAN/prerm"

mkdir -p "$SAIDA"
dpkg-deb --root-owner-group -Zxz --build "$P" "$SAIDA/kalango-shell_${VERSAO}_amd64.deb" >/dev/null
echo "$SAIDA/kalango-shell_${VERSAO}_amd64.deb"
