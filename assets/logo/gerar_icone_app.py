#!/usr/bin/env python3
"""Gera os ícones do app KalangOS Link a partir do ícone do KalangOS.

Usa o mesmo desenho de gerar_icone.py, com a frente (K e calango) separada do
fundo: o Android recorta o ícone na forma do aparelho (círculo, quadrado...) e
precisa das duas camadas. Precisa de numpy e Pillow. Uso:
    python3 assets/logo/gerar_icone_app.py
"""

import re
import tempfile
from pathlib import Path

import numpy as np
from PIL import Image

import gerar_icone as base

APP = base.RAIZ / 'app'
RES = APP / 'android/app/src/main/res'
S = base.S
NOITE = ((3, 5, 9), (6, 12, 30), (12, 46, 140))
DENSIDADES = {'mdpi': 1, 'hdpi': 1.5, 'xhdpi': 2, 'xxhdpi': 3, 'xxxhdpi': 4}


def fundo():
    camada = base.background(*NOITE)
    camada.alpha_composite(base.light_lines(False))
    return camada


def frente():
    """K, calango e rabo sobre transparente, recortados no desenho."""
    original = base.background, base.squircle
    base.background = lambda *_: Image.new('RGBA', (S, S), (0, 0, 0, 0))
    base.squircle = lambda tamanho: Image.new('L', (tamanho, tamanho), 255)
    with tempfile.TemporaryDirectory() as pasta:
        base.SAIDA = Path(pasta)
        base.compose('frente', *NOITE, (255, 255, 255), lines=False)
        img = Image.open(base.SAIDA / 'frente.png').convert('RGBA')
        img.load()
    base.background, base.squircle = original
    return img


def centrar(img, lado, raio):
    """Põe o desenho num quadrado, cabendo num círculo de `raio` (fração do lado)."""
    ys, xs = np.where(np.asarray(img)[..., 3] > 200)
    cx, cy = (xs.min() + xs.max()) / 2, (ys.min() + ys.max()) / 2
    escala = lado * raio / np.hypot(xs - cx, ys - cy).max()
    grande = img.resize([round(d * escala) for d in img.size], Image.LANCZOS)
    saida = Image.new('RGBA', (lado, lado), (0, 0, 0, 0))
    saida.paste(grande, (round(lado / 2 - cx * escala), round(lado / 2 - cy * escala)))
    return saida


def monocromatico(img):
    """Ícone temático do Android 13+: só a transparência conta. K cheio, calango mais leve."""
    p = np.asarray(img).astype(float)
    alfa = p[..., 3] * (0.45 + 0.55 * p[..., :3].min(axis=2) / 255)
    alfa[p[..., 3] < 200] = 0
    saida = np.full(p.shape, 255, 'uint8')
    saida[..., 3] = alfa.astype('uint8')
    return Image.fromarray(saida, 'RGBA')


def salvar(img, caminho, lado):
    caminho.parent.mkdir(parents=True, exist_ok=True)
    img.resize((lado, lado), Image.LANCZOS).save(caminho, optimize=True)


if __name__ == '__main__':
    desenho, atras = frente(), fundo().resize((1024, 1024), Image.LANCZOS)
    # Android: tela de 108 dp; só o círculo central de 66 dp nunca é cortado.
    camada = centrar(desenho, 1024, 33 / 108)
    mono = monocromatico(camada)
    for nome, d in DENSIDADES.items():
        lado = round(108 * d)
        salvar(camada, RES / f'mipmap-{nome}/ic_launcher_foreground.png', lado)
        salvar(mono, RES / f'mipmap-{nome}/ic_launcher_monochrome.png', lado)
        salvar(atras.convert('RGB'), RES / f'mipmap-{nome}/ic_launcher_background.png', lado)
    # iOS: quadrado cheio e sem transparência (o sistema arredonda).
    cheio = atras.copy()
    cheio.alpha_composite(centrar(desenho, 1024, 0.44))
    for alvo in (APP / 'ios/Runner/Assets.xcassets/AppIcon.appiconset').glob('Icon-App-*.png'):
        pontos, vezes = re.search(r'-([\d.]+)x[\d.]+@(\d)x', alvo.name).groups()
        salvar(cheio.convert('RGB'), alvo, round(float(pontos) * int(vezes)))
    # Windows e dentro do app: o ícone do KalangOS como ele é.
    oficial = Image.open(base.RAIZ / 'assets/logo/Kalango_Icone_Noite.png')
    oficial.save(APP / 'windows/runner/resources/app_icon.ico',
                 sizes=[(n, n) for n in (16, 24, 32, 48, 64, 128, 256)])
    salvar(oficial, APP / 'assets/icon.png', 384)
