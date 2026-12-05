from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
SIZE = 256
image = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
draw = ImageDraw.Draw(image)
draw.rounded_rectangle((4, 4, 252, 252), radius=54, fill="#161617")
draw.rounded_rectangle((50, 70, 174, 190), radius=18, fill="#1d1d1f", outline="#86868b", width=4)
draw.rounded_rectangle((72, 48, 204, 174), radius=18, fill="#f5f5f7")
draw.polygon(((118, 82), (118, 140), (166, 111)), fill="#000000")
draw.line((50, 214, 204, 214), fill="#f5f5f7", width=8)
for x in (50, 92, 134, 176):
    draw.ellipse((x, 226, x + 8, 234), fill="#a1a1a6")
image.save(ROOT / "tgsboom" / "assets" / "tgsboom.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
image.save(ROOT / "docs" / "icon.png")
