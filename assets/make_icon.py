"""產生工作列圖示。需要 Pillow：python assets/make_icon.py"""
import pathlib
from PIL import Image, ImageDraw
S = 1024; k = S / 64; C = "#303897"
im = Image.new("RGBA", (S, S)); d = ImageDraw.Draw(im)
r = lambda *a: [x * k for x in a]
d.rounded_rectangle(r(2, 6, 62, 59), 13 * k, fill=C)
d.rounded_rectangle(r(3.75, 7.75, 60.25, 53.75), 11 * k, fill="#E4E8FF")
d.rounded_rectangle(r(13, 14, 31, 47), 4 * k, outline=C, width=int(3.8 * k))
d.ellipse(r(17.5, 30, 26.5, 39), outline=C, width=int(3 * k))
d.ellipse(r(20, 20, 24, 24), fill=C)
for q in (8, 16): d.arc(r(33 - q, 31 - q, 33 + q, 31 + q), -48, 48, fill=C, width=int(4 * k))
o = pathlib.Path(__file__).parent.parent / "app/src-tauri/icons"
b = im.resize((256, 256), Image.LANCZOS)
b.save(o / "icon.png"); b.save(o / "icon.ico", sizes=[(n, n) for n in (16, 20, 24, 32, 48, 256)])
