#!/usr/bin/env python3
"""Avatares em foto do KalangOS (Configurações → Usuários → foto da conta).

Fotos reais de licença livre (domínio público ou CC0, do Wikimedia Commons;
as do espaço são da NASA), recortadas num quadrado de 512×512 com o assunto
no meio, para a galeria "Escolher foto" (como os avatares do macOS). O do
calango é recortado do papel de parede ``CalangoPedra`` do próprio projeto.
O avatar com o ícone da marca continua sendo desenhado por ``gerar.py``.

As fotos são baixadas do Commons pelo título (miniatura de 1600 px, que sobra
para 512) e guardadas em ``distro/.cache/avatares``; rodar de novo não baixa
outra vez. Os créditos vão para ``CREDITOS.txt`` junto dos avatares.

Uso::

    python3 assets/avatares/fotos.py [PASTA]

Padrão: distro/config/includes.chroot/usr/share/kalango/avatares.
Precisa do Pillow. Foto nova: acrescente na tabela ``FOTOS`` só arquivos com
licença "Public domain" ou "CC0" (o script recusa os outros).
"""

import json
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

from PIL import Image, ImageOps

LADO = 512
RAIZ = Path(__file__).resolve().parents[2]
SAIDA = Path(sys.argv[1]) if len(sys.argv) > 1 else RAIZ / "distro/config/includes.chroot/usr/share/kalango/avatares"
CACHE = RAIZ / "distro/.cache/avatares"
# Cliente genérico: o Commons pede um User-Agent que identifique o programa.
UA = "KalangOS-avatares/1.0 (gerador de avatares)"
LICENCAS_OK = re.compile(r"^(CC0|Public domain)", re.I)

# Nome do avatar → (arquivo no Commons, centro x, centro y, lado).
# Centro em fração da largura/altura; lado em fração do menor lado da foto.
FOTOS = {
    "arara": ("Ara ararauna portrait Rhodes.jpg", 0.60, 0.42, 0.80),
    "cachorro": ("Labrador Retriever portrait.jpg", 0.56, 0.50, 1.00),
    "cafe": ("Latte art heart Garden Caffé Portugal 20190118.jpg", 0.50, 0.33, 0.62),
    "foguete": ("Iridium-1 Launch (32312419215).jpg", 0.50, 0.55, 1.00),
    "gato": ("Orange Tabby, Staring.jpg", 0.45, 0.42, 0.85),
    "girassol": ("Helianthus annuusPFP.jpg", 0.50, 0.32, 0.62),
    "ipe": ("Flores de ipê rosa.jpg", 0.50, 0.50, 1.00),
    "lua": ("Full moon.jpeg", 0.50, 0.50, 1.00),
    "mandacaru": ("Cereus jamacaru 00.jpg", 0.50, 0.42, 1.00),
    "montanha": ("Lake Mountain Landscape.jpg", 0.32, 0.50, 1.00),
    "onda": ("Big ocean surf wave (Unsplash).jpg", 0.30, 0.50, 1.00),
    "saturno": ("PIA05380 - Saturn from Cassini Orbiter (square).jpg", 0.50, 0.50, 0.78),
    "terra": ("The Blue Marble (remastered).jpg", 0.50, 0.50, 0.97),
}

# Recorte do papel de parede do projeto: (arquivo, centro x, centro y, lado).
PROPRIAS = {
    "calango": (RAIZ / "assets/wallpapers/16x9/Kalango_CalangoPedra_3840x2160.jpg", 0.66, 0.58, 0.62),
}


def baixar(url: str) -> bytes:
    """GET com nova tentativa quando o Commons limita (HTTP 429)."""
    for tentativa in range(6):
        try:
            req = urllib.request.Request(url, headers={"User-Agent": UA})
            return urllib.request.urlopen(req, timeout=60).read()
        except urllib.error.HTTPError as e:
            if e.code != 429:
                raise
            time.sleep(10 * (tentativa + 1))
    raise SystemExit(f"o Commons recusou: {url}")


def metadados(titulos: list[str]) -> dict[str, dict]:
    """Endereço da miniatura, licença, autor e página de cada arquivo."""
    q = urllib.parse.urlencode({
        "action": "query", "format": "json", "prop": "imageinfo",
        "titles": "|".join("File:" + t for t in titulos),
        "iiprop": "url|extmetadata", "iiurlwidth": 1600,
    })
    dados = json.loads(baixar("https://commons.wikimedia.org/w/api.php?" + q))
    # O Commons devolve os títulos normalizados (espaços, maiúsculas).
    normal = {n["to"]: n["from"] for n in dados["query"].get("normalized", [])}
    saida = {}
    for p in dados["query"]["pages"].values():
        if "imageinfo" not in p:
            raise SystemExit(f"arquivo não encontrado no Commons: {p['title']}")
        ii = p["imageinfo"][0]
        m = ii["extmetadata"]
        titulo = normal.get(p["title"], p["title"])[5:]
        saida[titulo] = {
            "thumb": ii["thumburl"],
            "pagina": ii["descriptionurl"],
            "licenca": m.get("LicenseShortName", {}).get("value", ""),
            "autor": re.sub(r"<[^>]+>", "", m.get("Artist", {}).get("value", "")).strip(),
        }
    return saida


def recortar(img: Image.Image, cx: float, cy: float, lado: float) -> Image.Image:
    """Quadrado de `lado` × menor lado, centrado em (cx, cy) e preso à foto."""
    img = ImageOps.exif_transpose(img).convert("RGB")
    w, h = img.size
    s = round(min(w, h) * lado)
    x = min(max(round(w * cx - s / 2), 0), w - s)
    y = min(max(round(h * cy - s / 2), 0), h - s)
    return img.crop((x, y, x + s, y + s)).resize((LADO, LADO), Image.LANCZOS)


def gravar(img: Image.Image, nome: str) -> None:
    destino = SAIDA / f"{nome}.jpg"
    img.save(destino, quality=88, optimize=True, progressive=True)
    print(destino)


def main() -> None:
    SAIDA.mkdir(parents=True, exist_ok=True)
    CACHE.mkdir(parents=True, exist_ok=True)
    info = metadados([t for t, *_ in FOTOS.values()])
    creditos = [
        "Avatares em foto do KalangOS (assets/avatares/fotos.py).",
        "Todas as fotos são de domínio público ou CC0; os créditos ficam aqui por cortesia.",
        "",
    ]
    for nome, (titulo, cx, cy, lado) in sorted(FOTOS.items()):
        meta = info[titulo]
        if not LICENCAS_OK.match(meta["licenca"]):
            raise SystemExit(f"{titulo}: licença {meta['licenca']!r} não é domínio público nem CC0")
        cache = CACHE / re.sub(r"[^A-Za-z0-9.]+", "_", titulo)
        if not cache.exists():
            cache.write_bytes(baixar(meta["thumb"]))
            time.sleep(2)
        gravar(recortar(Image.open(cache), cx, cy, lado), nome)
        creditos.append(f"{nome}.jpg: {titulo} — {meta['autor'] or 'autor desconhecido'} ({meta['licenca']})")
        creditos.append(f"    {meta['pagina']}")
    for nome, (arquivo, cx, cy, lado) in sorted(PROPRIAS.items()):
        gravar(recortar(Image.open(arquivo), cx, cy, lado), nome)
        creditos.append(f"{nome}.jpg: papel de parede CalangoPedra do KalangOS (GPL-3.0-or-later)")
    (SAIDA / "CREDITOS.txt").write_text("\n".join(creditos) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
