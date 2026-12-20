from PIL import Image
# # = blanc, R = rouge (accent), . = noir
G = [
"................",
".......##.......",
".......##.......",
"....##.##.##....",
".....######.....",
"......####......",
".......##.......",
"..RRRRRRRRRRRR..",
"..RRRRRRRRRRRR..",
".......##.......",
"......####......",
".....######.....",
"....##.##.##....",
".......##.......",
".......##.......",
"................",
]
COL = {"#": (255, 255, 255, 255), "R": (230, 30, 40, 255)}
im = Image.new("RGBA", (16, 16), (0, 0, 0, 255))
for y, row in enumerate(G):
    for x, c in enumerate(row):
        if c in COL:
            im.putpixel((x, y), COL[c])
big = im.resize((256, 256), Image.NEAREST)
big.save("assets/icon.ico", sizes=[(16, 16), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
big.save("assets/icon.png")
