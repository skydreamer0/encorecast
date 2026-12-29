"""產生程式圖示：連結符號，中間是聲波。需要 Pillow：python assets/make_icon.py"""
import math
import pathlib

from PIL import Image, ImageDraw

SCALE = 32  # 先畫大再縮小，邊緣才平滑
DARK, TILE = "#211f1d", "#e9a26b"


def bezier(a, b, c, d):
    for i in range(201):
        t = i / 200
        u = 1 - t
        yield tuple(u**3 * p + 3 * u * u * t * q + 3 * u * t * t * r + t**3 * s for p, q, r, s in zip(a, b, c, d))


def draw(size, corner=14):
    small = size <= 24  # 縮到很小時，線條加粗、上下拉開
    w, r, left, tip, dy = (7, 18, 22.5, 25, 9) if small else (6, 15, 22, 25, 7.5)
    im = Image.new("RGBA", (64 * SCALE,) * 2)
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((0, 0, 64 * SCALE - 1, 64 * SCALE - 1), corner * SCALE, fill=TILE)

    def stroke(points):
        for x, y in points:
            d.ellipse([v * SCALE for v in (x - w / 2, y - w / 2, x + w / 2, y + w / 2)], fill=DARK)

    half = [(tip - (tip - left) * i / 40, 32 - r) for i in range(41)]
    half += [(left - r * math.sin(math.pi * i / 400), 32 - r * math.cos(math.pi * i / 400)) for i in range(401)]
    half += [(left + (tip - left) * i / 40, 32 + r) for i in range(41)]
    stroke(half)
    stroke((64 - x, y) for x, y in half)
    stroke(bezier((20, 32), (23.5, 32 - dy), (27.5, 32 - dy), (32, 32)))
    stroke(bezier((32, 32), (36.5, 32 + dy), (40.5, 32 + dy), (44, 32)))
    return im.resize((size, size), Image.LANCZOS)


out = pathlib.Path(__file__).parent.parent / "app/src-tauri/icons"
draw(256).save(out / "icon.png")
sizes = (16, 20, 24, 32, 48, 256)
images = [draw(n) for n in sizes]
images[-1].save(out / "icon.ico", sizes=[(n, n) for n in sizes], append_images=images[:-1])
for n, image in zip(sizes[:4], images):
    image.save(out / f"tray-{n}.png")
draw(180, 0).convert("RGB").save(out / "phone.png")  # iPhone 會自己切圓角
