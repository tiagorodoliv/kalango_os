#!/usr/bin/env python3
"""Avatar da marca do KalangOS (Configurações → Usuários → foto da conta).

O ícone real da marca (ui/brand) sobre um degradê, 512×512 PNG. Os outros
avatares são fotos reais, feitas por ``fotos.py``.

Uso: python3 assets/avatares/gerar.py [PASTA]
Padrão: distro/config/includes.chroot/usr/share/kalango/avatares
Precisa de python3-cairo e python3-pil.
"""
import os
import sys

import cairo
from PIL import Image

LADO = 512
RAIZ = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SAIDA = sys.argv[1] if len(sys.argv) > 1 else os.path.join(
    RAIZ, "distro/config/includes.chroot/usr/share/kalango/avatares")


def cor(hexa, a=1.0):
    """'#rrggbb' → (r, g, b, a) de 0 a 1."""
    h = hexa.lstrip("#")
    return tuple(int(h[i:i + 2], 16) / 255 for i in (0, 2, 4)) + (a,)


def fundo(ctx, topo, base):
    """Degradê vertical cobrindo o quadrado."""
    g = cairo.LinearGradient(0, 0, 0, LADO)
    g.add_color_stop_rgba(0, *cor(topo))
    g.add_color_stop_rgba(1, *cor(base))
    ctx.set_source(g)
    ctx.paint()


def kalango(ctx):
    """Ícone real da marca sobre o degradê da cor de destaque (ciano)."""
    fundo(ctx, "#0e3a4a", "#07090d")
    icone = os.path.join(RAIZ, "ui/brand/kalango-icon.png")
    img = Image.open(icone).convert("RGBA")
    img.thumbnail((360, 360), Image.LANCZOS)
    tmp = os.path.join(SAIDA, ".icone.png")
    img.save(tmp)
    surf = cairo.ImageSurface.create_from_png(tmp)
    os.remove(tmp)
    ctx.set_source_surface(surf, (LADO - surf.get_width()) / 2, (LADO - surf.get_height()) / 2)
    ctx.paint()


AVATARES = [("kalango", kalango)]


def main():
    os.makedirs(SAIDA, exist_ok=True)
    for nome, desenho in AVATARES:
        surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, LADO, LADO)
        ctx = cairo.Context(surf)
        desenho(ctx)
        destino = os.path.join(SAIDA, f"{nome}.png")
        surf.write_to_png(destino)
        # Pillow recomprime (o PNG do cairo sai sem compressão boa) e tira o alfa.
        Image.open(destino).convert("RGB").save(destino, optimize=True)
        print(destino)


if __name__ == "__main__":
    main()
