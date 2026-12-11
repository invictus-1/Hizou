# Made-up pictures for tests/edit.mjs: python -I edit-pics.py <folder>, or --size <file> to print WxH.
import sys
from PIL import Image, ImageDraw

if sys.argv[1] == '--size':
    with Image.open(sys.argv[2]) as im:
        print(f'{im.width}x{im.height}')
    sys.exit()

if sys.argv[1] == '--pixel':
    # The colour at a place given as fractions of the width and height.
    with Image.open(sys.argv[2]) as im:
        im = im.convert('RGB')
        print(*im.getpixel((int(float(sys.argv[3]) * im.width), int(float(sys.argv[4]) * im.height))))
    sys.exit()

to = sys.argv[1]


def scene(w, h, sky, ground):
    im = Image.new('RGB', (w, h), sky)
    d = ImageDraw.Draw(im)
    d.rectangle([0, h * 2 // 3, w, h], fill=ground)
    d.ellipse([w // 8, h // 8, w // 8 + h // 4, h // 8 + h // 4], fill=(255, 220, 90))
    d.text((w // 2, h // 2), 'TOP LEFT ->', fill=(0, 0, 0))
    return im


scene(1200, 800, (120, 170, 230), (40, 90, 160)).save(f'{to}/sea.jpg', quality=92)
scene(600, 900, (230, 230, 210), (60, 140, 60)).save(f'{to}/plant.png')
scene(400, 300, (200, 120, 90), (90, 60, 40)).save(f'{to}/old.bmp')
frames = [Image.new('RGB', (200, 200), (i * 60, 100, 200)) for i in range(4)]
frames[0].save(f'{to}/wave.gif', save_all=True, append_images=frames[1:], duration=200, loop=0)
