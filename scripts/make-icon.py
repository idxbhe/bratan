# Convert the project-root icon.png to the Windows app resource and preview.
# Use the same artwork for the notification overlay, with an orange tint.
import argparse
import pathlib
from PIL import Image, ImageOps

root = pathlib.Path(__file__).resolve().parent.parent
icon = root / "assets" / "icon"
sizes = [(n, n) for n in (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)]


def app_icon():
    with Image.open(root / "icon.png") as source:
        if source.width != source.height or source.width < 256:
            raise ValueError("icon.png must be square and at least 256 pixels wide")
        image = source.convert("RGBA")
    image.save(icon / "bratan.ico", format="ICO", sizes=sizes)
    image.resize((256, 256), Image.Resampling.LANCZOS).save(icon / "bratan-256.png", optimize=True)
    return image


def badge(image):
    overlay = ImageOps.colorize(image.convert("L"), "#8a2700", "#fff3d6", mid="#ff7300")
    overlay.putalpha(image.getchannel("A"))
    overlay.save(icon / "bratan-badge.ico", format="ICO", sizes=sizes[:4])


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--badge", action="store_true", help="also render the notification badge")
    args = parser.parse_args()
    image = app_icon()
    if args.badge:
        badge(image)
