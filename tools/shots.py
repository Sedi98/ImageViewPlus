"""Window shots from shoot-all.ps1. `sheet`: contact sheets to look at. `diff`: what changed
against target/ui/before (copy `shots` there before a change)."""
import glob, os, sys
from PIL import Image, ImageChops, ImageDraw

UI = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'target', 'ui')
AREA = (8, 60)  # window frame and title bar


def shots():
    return sorted(glob.glob(os.path.join(UI, 'shots', '*.png')))


def canvas(path):
    im = Image.open(path).convert('RGB')
    return im.crop((*AREA, im.width - AREA[0], im.height))


def sheet(files, cols, width, name):
    if not files:
        return
    tiles = []
    for f in files:
        im = canvas(f)
        im = im.resize((width, width * im.height // im.width), Image.LANCZOS)
        tile = Image.new('RGB', (width, im.height + 18), (255, 0, 255))
        tile.paste(im, (0, 18))
        ImageDraw.Draw(tile).text((4, 3), os.path.basename(f)[:-4].split('__', 1)[-1][-60:], fill='white')
        tiles.append(tile)
    h = tiles[0].height
    out = Image.new('RGB', (cols * (width + 4), -(-len(tiles) // cols) * (h + 4)), (255, 0, 255))
    for i, tile in enumerate(tiles):
        out.paste(tile, (i % cols * (width + 4), i // cols * (h + 4)))
    out.save(os.path.join(UI, name))
    print(os.path.abspath(os.path.join(UI, name)))


if sys.argv[1:] == ['diff']:
    for f in shots():
        old = os.path.join(UI, 'before', os.path.basename(f))
        if not os.path.exists(old):
            print('new', os.path.basename(f))
        elif max(e[1] for e in ImageChops.difference(canvas(old), canvas(f)).getextrema()) > 1:
            print('diff', os.path.basename(f))
else:
    apng = [f for f in shots() if os.path.basename(f).startswith('apng__')]
    sheet(apng, 8, 170, 'sheet-apng.png')
    sheet([f for f in shots() if f not in apng], 3, 440, 'sheet.png')
