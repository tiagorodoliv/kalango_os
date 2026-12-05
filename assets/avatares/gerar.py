#!/usr/bin/env python3
"""Avatares padrão do KalangOS (Configurações → Usuários → foto da conta).

Desenhos próprios, em vetor (pycairo), 512×512 PNG: fundo em degradê e uma
figura simples. O do Kalango usa o ícone real da marca (ui/brand).

Uso: python3 assets/avatares/gerar.py [PASTA]
Padrão: distro/config/includes.chroot/usr/share/kalango/avatares
Precisa de python3-cairo e python3-pil.
"""
import math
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


def circulo(ctx, x, y, r, c):
    ctx.arc(x, y, r, 0, 2 * math.pi)
    ctx.set_source_rgba(*c)
    ctx.fill()


def pilula(ctx, x, y, w, h, c):
    """Retângulo de pontas redondas (raio = metade da largura)."""
    r = w / 2
    ctx.new_sub_path()
    ctx.arc(x + r, y + r, r, math.pi, 2 * math.pi)
    ctx.arc(x + r, y + h - r, r, 0, math.pi)
    ctx.close_path()
    ctx.set_source_rgba(*c)
    ctx.fill()


def mandacaru(ctx):
    fundo(ctx, "#f6a04d", "#c2410c")
    circulo(ctx, 360, 170, 70, cor("#fde68a", 0.9))
    ctx.rectangle(0, 400, LADO, 112)
    ctx.set_source_rgba(*cor("#7c2d12", 0.55))
    ctx.fill()
    verde = cor("#166534")
    pilula(ctx, 222, 130, 68, 330, verde)          # tronco
    pilula(ctx, 120, 220, 56, 150, verde)          # braço esquerdo
    ctx.rectangle(148, 320, 100, 44)
    ctx.set_source_rgba(*verde)
    ctx.fill()
    pilula(ctx, 336, 180, 56, 150, verde)          # braço direito
    ctx.rectangle(264, 280, 100, 44)
    ctx.fill()
    ctx.set_source_rgba(*cor("#22c55e", 0.6))       # gomos
    ctx.set_line_width(5)
    for x in (244, 268):
        ctx.move_to(x, 160)
        ctx.line_to(x, 440)
    ctx.stroke()
    circulo(ctx, 256, 128, 14, cor("#f472b6"))       # flor


def sol(ctx):
    fundo(ctx, "#fde047", "#f97316")
    ctx.save()
    ctx.translate(256, 230)
    for i in range(12):
        ctx.rotate(math.pi / 6)
        ctx.move_to(-14, -110)
        ctx.line_to(0, -170)
        ctx.line_to(14, -110)
        ctx.close_path()
    ctx.set_source_rgba(*cor("#fff7ed", 0.85))
    ctx.fill()
    ctx.restore()
    circulo(ctx, 256, 230, 92, cor("#fff7ed"))
    ctx.move_to(0, 420)
    ctx.curve_to(150, 360, 330, 470, LADO, 390)
    ctx.line_to(LADO, LADO)
    ctx.line_to(0, LADO)
    ctx.close_path()
    ctx.set_source_rgba(*cor("#b45309", 0.85))
    ctx.fill()


def lua(ctx):
    fundo(ctx, "#1e1b4b", "#4338ca")
    for x, y, r in ((90, 110, 5), (420, 90, 4), (380, 400, 6), (120, 380, 4), (200, 70, 3), (450, 260, 3)):
        circulo(ctx, x, y, r, cor("#e0e7ff"))
    ctx.push_group()                                  # lua crescente: círculo menos círculo
    circulo(ctx, 256, 256, 130, cor("#fef9c3"))
    ctx.set_operator(cairo.OPERATOR_CLEAR)
    circulo(ctx, 316, 216, 118, cor("#000000"))
    ctx.set_operator(cairo.OPERATOR_OVER)
    ctx.pop_group_to_source()
    ctx.paint()


def onda(ctx):
    fundo(ctx, "#67e8f9", "#0e7490")
    for i, (y, c) in enumerate(((250, "#22d3ee"), (320, "#0891b2"), (390, "#155e75"))):
        ctx.move_to(0, y)
        for k in range(4):
            x0 = k * 128
            ctx.curve_to(x0 + 32, y - 40, x0 + 96, y - 40, x0 + 128, y)
        ctx.line_to(LADO, LADO)
        ctx.line_to(0, LADO)
        ctx.close_path()
        ctx.set_source_rgba(*cor(c, 0.9))
        ctx.fill()
    circulo(ctx, 380, 130, 46, cor("#fefce8", 0.95))


def montanha(ctx):
    fundo(ctx, "#a5b4fc", "#6366f1")
    circulo(ctx, 150, 140, 40, cor("#fef3c7"))
    ctx.move_to(-20, 450)
    ctx.line_to(170, 200)
    ctx.line_to(330, 450)
    ctx.close_path()
    ctx.set_source_rgba(*cor("#312e81"))
    ctx.fill()
    ctx.move_to(150, 470)
    ctx.line_to(340, 160)
    ctx.line_to(540, 470)
    ctx.close_path()
    ctx.set_source_rgba(*cor("#1e1b4b"))
    ctx.fill()
    ctx.move_to(340, 160)                            # neve
    ctx.line_to(296, 232)
    ctx.line_to(322, 220)
    ctx.line_to(340, 240)
    ctx.line_to(360, 220)
    ctx.line_to(386, 234)
    ctx.close_path()
    ctx.set_source_rgba(*cor("#f8fafc"))
    ctx.fill()
    ctx.rectangle(0, 440, LADO, 72)
    ctx.set_source_rgba(*cor("#0f172a"))
    ctx.fill()


def folha(ctx):
    fundo(ctx, "#bbf7d0", "#15803d")
    ctx.save()
    ctx.translate(256, 256)
    ctx.rotate(-math.pi / 4)
    ctx.move_to(0, -170)
    ctx.curve_to(120, -90, 120, 90, 0, 170)
    ctx.curve_to(-120, 90, -120, -90, 0, -170)
    ctx.set_source_rgba(*cor("#166534"))
    ctx.fill()
    ctx.set_source_rgba(*cor("#86efac"))
    ctx.set_line_width(8)
    ctx.move_to(0, -150)
    ctx.line_to(0, 210)
    ctx.stroke()
    ctx.set_line_width(5)
    for y in (-90, -30, 30, 90):
        ctx.move_to(0, y + 30)
        ctx.line_to(60, y - 10)
        ctx.move_to(0, y + 30)
        ctx.line_to(-60, y - 10)
    ctx.stroke()
    ctx.restore()


def ipe(ctx):
    """Flor do ipê-amarelo."""
    fundo(ctx, "#38bdf8", "#0369a1")
    ctx.save()
    ctx.translate(256, 256)
    for i in range(5):
        ctx.rotate(2 * math.pi / 5)
        ctx.save()
        ctx.translate(0, -95)
        ctx.scale(1, 1.35)
        circulo(ctx, 0, 0, 72, cor("#facc15"))
        ctx.restore()
    circulo(ctx, 0, 0, 52, cor("#ca8a04"))
    circulo(ctx, 0, 0, 26, cor("#7c2d12"))
    ctx.restore()


def gato(ctx):
    fundo(ctx, "#fbcfe8", "#db2777")
    laranja = cor("#f59e0b")
    for lado in (-1, 1):                              # orelhas
        ctx.move_to(256 + lado * 150, 120)
        ctx.line_to(256 + lado * 40, 190)
        ctx.line_to(256 + lado * 140, 260)
        ctx.close_path()
        ctx.set_source_rgba(*laranja)
        ctx.fill()
    ctx.save()
    ctx.translate(256, 290)
    ctx.scale(1.15, 1)
    circulo(ctx, 0, 0, 140, laranja)
    ctx.restore()
    for lado in (-1, 1):
        circulo(ctx, 256 + lado * 55, 270, 20, cor("#1f2937"))
        circulo(ctx, 256 + lado * 55 + 6, 263, 6, cor("#ffffff"))
    ctx.move_to(240, 315)
    ctx.line_to(272, 315)
    ctx.line_to(256, 333)
    ctx.close_path()
    ctx.set_source_rgba(*cor("#be185d"))
    ctx.fill()
    ctx.set_source_rgba(*cor("#78350f"))
    ctx.set_line_width(4)
    for lado in (-1, 1):
        for dy in (-10, 10):
            ctx.move_to(256 + lado * 70, 330 + dy / 2)
            ctx.line_to(256 + lado * 170, 320 + dy * 2)
    ctx.stroke()


def planeta(ctx):
    fundo(ctx, "#312e81", "#0f172a")
    for x, y, r in ((80, 90, 4), (440, 120, 3), (420, 430, 5), (90, 420, 3), (300, 60, 3)):
        circulo(ctx, x, y, r, cor("#e0e7ff"))
    circulo(ctx, 256, 256, 110, cor("#a78bfa"))
    circulo(ctx, 226, 226, 40, cor("#c4b5fd", 0.6))
    ctx.save()
    ctx.translate(256, 256)
    ctx.rotate(-0.35)
    ctx.scale(1, 0.28)
    ctx.arc(0, 0, 190, 0, 2 * math.pi)
    ctx.restore()
    ctx.set_source_rgba(*cor("#fbbf24"))
    ctx.set_line_width(14)
    ctx.stroke()


def foguete(ctx):
    fundo(ctx, "#0ea5e9", "#1e3a8a")
    ctx.save()
    ctx.translate(256, 256)
    ctx.rotate(math.pi / 4)
    ctx.move_to(0, -180)                              # corpo
    ctx.curve_to(70, -120, 70, 60, 50, 110)
    ctx.line_to(-50, 110)
    ctx.curve_to(-70, 60, -70, -120, 0, -180)
    ctx.set_source_rgba(*cor("#f1f5f9"))
    ctx.fill()
    circulo(ctx, 0, -50, 30, cor("#38bdf8"))
    circulo(ctx, 0, -50, 18, cor("#0c4a6e"))
    for lado in (-1, 1):                              # aletas
        ctx.move_to(lado * 50, 40)
        ctx.line_to(lado * 100, 130)
        ctx.line_to(lado * 40, 110)
        ctx.close_path()
        ctx.set_source_rgba(*cor("#ef4444"))
        ctx.fill()
    ctx.move_to(-30, 115)                             # fogo
    ctx.curve_to(-20, 170, 20, 170, 30, 115)
    ctx.set_source_rgba(*cor("#fbbf24"))
    ctx.fill()
    ctx.restore()


def cafe(ctx):
    fundo(ctx, "#fde68a", "#b45309")
    ctx.set_source_rgba(*cor("#fef3c7", 0.8))         # vapor
    ctx.set_line_width(10)
    ctx.set_line_cap(cairo.LINE_CAP_ROUND)
    for x in (210, 256, 302):
        ctx.move_to(x, 190)
        ctx.curve_to(x - 20, 160, x + 20, 140, x, 110)
    ctx.stroke()
    ctx.move_to(130, 220)                             # xícara
    ctx.line_to(382, 220)
    ctx.curve_to(372, 360, 330, 400, 256, 400)
    ctx.curve_to(182, 400, 140, 360, 130, 220)
    ctx.set_source_rgba(*cor("#7c2d12"))
    ctx.fill()
    ctx.arc(390, 280, 40, -math.pi / 2, math.pi / 2)
    ctx.set_line_width(18)
    ctx.stroke()
    ctx.save()
    ctx.translate(256, 420)
    ctx.scale(1, 0.18)
    circulo(ctx, 0, 0, 170, cor("#78350f"))
    ctx.restore()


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


AVATARES = [
    ("kalango", kalango), ("mandacaru", mandacaru), ("sol", sol), ("lua", lua),
    ("onda", onda), ("montanha", montanha), ("folha", folha), ("ipe", ipe),
    ("gato", gato), ("planeta", planeta), ("foguete", foguete), ("cafe", cafe),
]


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
