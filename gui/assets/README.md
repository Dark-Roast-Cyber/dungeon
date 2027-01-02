# App icon and menu entry

`icon.svg` is the source: the castle that `dungeon` draws in a terminal. The other icons are made
from it. After a change, run this here and look at the small sizes on a light and a dark background:

```sh
for size in 16 32 48 64 128 256 512; do inkscape icon.svg -w $size -h $size -o icon-$size.png; done
uv run --no-project --with pillow==12.3.0 python - <<'PY'
from PIL import Image
icons = {size: Image.open(f"icon-{size}.png") for size in (16, 32, 48, 64, 128, 256, 512)}
small = [icons[size] for size in (16, 32, 48, 64, 128)]
icons[256].save("icon.ico", sizes=[(i.width, i.width) for i in [*small, icons[256]]], append_images=small)
icons[512].save("icon.icns", append_images=[*small, icons[256]])
PY
```

| File | Used for |
| --- | --- |
| `icon.svg`, `io.darkroastcyber.dungeon.desktop` | the application menu on Linux, by `scripts/install.sh` and `install-local.sh` |
| `icon.ico` | `dungeon-gui.exe` |
| `icon.icns` | `Dungeon.app` |
