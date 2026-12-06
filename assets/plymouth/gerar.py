#!/usr/bin/env python3
"""Imagens do tema Plymouth do KalangOS (tela de ligar/desligar).

Só a biblioteca padrão (sem Pillow): desenha com supersampling e grava PNG
RGBA. Saída em distro/config/includes.chroot/usr/share/plymouth/themes/kalango/
(o logotipo é copiado de ui/brand).

Uso:  python3 assets/plymouth/gerar.py
"""
import shutil
import struct
import zlib
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[2]
SAIDA = RAIZ / "distro/config/includes.chroot/usr/share/plymouth/themes/kalango"
SS = 4  # amostras por eixo


def png(caminho: Path, w: int, h: int, pixels: list) -> None:
    """Grava pixels RGBA (lista de tuplas, linha a linha) como PNG."""
    linhas = b"".join(
        b"\x00" + b"".join(bytes(p) for p in pixels[y * w:(y + 1) * w]) for y in range(h)
    )

    def bloco(tipo: bytes, dados: bytes) -> bytes:
        return struct.pack(">I", len(dados)) + tipo + dados + struct.pack(">I", zlib.crc32(tipo + dados))

    caminho.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + bloco(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
        + bloco(b"IDAT", zlib.compress(linhas, 9))
        + bloco(b"IEND", b"")
    )


def retangulo(w, h, raio, fundo, borda=None, espessura=0):
    """Retângulo arredondado com borda opcional, antisserrilhado."""

    def dentro(x, y, r, margem):
        # distância ao retângulo arredondado encolhido por `margem`
        x0, y0, x1, y1 = margem + r, margem + r, w - margem - r, h - margem - r
        dx = max(x0 - x, 0, x - x1)
        dy = max(y0 - y, 0, y - y1)
        return dx * dx + dy * dy <= r * r

    pixels = []
    for py in range(h):
        for px in range(w):
            fora = meio = 0
            for sy in range(SS):
                for sx in range(SS):
                    x, y = px + (sx + 0.5) / SS, py + (sy + 0.5) / SS
                    if dentro(x, y, raio, 0):
                        fora += 1
                        if dentro(x, y, max(raio - espessura, 0), espessura):
                            meio += 1
            n = SS * SS
            cobre, interior = fora / n, meio / n
            if borda is None:
                cor, a = fundo, cobre
            else:
                # mistura borda (anel) e fundo (interior)
                anel = cobre - interior
                a = cobre
                cor = tuple(
                    round((fundo[i] * interior + borda[i] * anel) / cobre) if cobre else 0 for i in range(3)
                )
            pixels.append((*cor, round(255 * a)))
    return pixels


def main() -> None:
    SAIDA.mkdir(parents=True, exist_ok=True)
    ciano = (0x3D, 0xD6, 0xF5)
    # Pontinho da animação (cor de destaque padrão).
    png(SAIDA / "ponto.png", 12, 12, retangulo(12, 12, 6, ciano))
    # Campo da senha (disco criptografado): tile + borda do tema escuro.
    png(SAIDA / "campo.png", 320, 44, retangulo(320, 44, 10, (0x13, 0x19, 0x20), (0x1E, 0x2A, 0x33), 1.5))
    # Bolinha da senha digitada.
    png(SAIDA / "bolinha.png", 10, 10, retangulo(10, 10, 5, (0xE6, 0xED, 0xF3)))
    shutil.copyfile(RAIZ / "ui/brand/kalango-logo.png", SAIDA / "kalango-logo.png")


if __name__ == "__main__":
    main()
