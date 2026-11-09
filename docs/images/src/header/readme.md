# The header picture

`docs/images/header.png`, the picture at the top of the README, is made in two
steps from `header-white.png`, the maintainer's picture on white:

```sh
# The picture cut out of its white background: header-full.png, transparent
python3 -I docs/images/src/header/cutout.py docs/images/src/header/header-white.png docs/images/src/header/header-full.png 40 2

# Reduced to 384 x 256 with a Lanczos filter (the last of 1025 rows dropped for the 3:2 shape)
python3 -I -c 'from PIL import Image; Image.open("docs/images/src/header/header-full.png").crop((0, 0, 1535, 1024)).resize((384, 256), Image.LANCZOS).save("docs/images/header.png", optimize=True)'
```

Both need Python 3 and Pillow. `cutout.py` says how it tells the background
from the robot's own white. Look at the result on a dark page as well as a
light one before committing it with the change to its source.

The picture shows the Rust logo, © the Rust Foundation under CC BY 4.0
(rust-lang/rust-artwork), and the WebAssembly logo, under CC0 1.0
(WebAssembly/web-assembly-logo). Each mark is its owner's trademark, shown
to say what remo is built with.
