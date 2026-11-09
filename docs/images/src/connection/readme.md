# The connection picture

`docs/images/connection.svg`, the picture under "What is this" in the
README, is built from the files here:

```sh
python3 -I docs/images/src/connection/make.py
```

It needs Python 3 and nothing else, and writes the SVG in place. Commit the
SVG with the change to its sources.

- `template.svg`: the picture itself, hand-written: the browser window, remo-proxy,
  the remote computer's monitor, the layers between them and every word. Its
  `<!--ICON name x y-->` markers say where each logo goes.
- `make.py`: draws each logo as a phone's app icon (a superellipse tile),
  picks the tiles' colours for the light and the dark page, and embeds the
  logos and the two robots.
- `remo-128.png`: the robot head, the 128 px frame of
  `docs/images/src/favicon/favicon.ico`.
- `remo-proxy-160x144.png`: remo-proxy's robot and shield, from the
  maintainer's `remo-proxy.png` beside it, with its background and the three strokes
  above the shield removed.
- `logos/`: each mark as its project publishes it, with that project's licence.

The picture follows the reader's light or dark setting by its own CSS
(`prefers-color-scheme`), as GitHub shows an SVG in a README.

## The logos

Each mark is its owner's trademark, shown to say what remo runs with.

| File | From | Licence |
|---|---|---|
| `simple-icons-nginx.svg`, `simple-icons-rust.svg` | [simple-icons](https://github.com/simple-icons/simple-icons) | CC0 1.0, `license-simple-icons.md` |
| `devicon-windows11.svg`, `devicon-wasm.svg` | [devicon](https://github.com/devicons/devicon) | MIT, `license-devicon` |
| `browser-logos-{chrome,edge,firefox,safari}.svg` | [browser-logos](https://github.com/alrra/browser-logos) | MIT, `license-browser-logos` |
| `svg-logos-linux-tux.svg`, `svg-logos-cloudflare-icon.svg` | [SVG Logos](https://github.com/gilbarbara/logos) | CC0 1.0, `license-svg-logos` |

The Rust and WebAssembly tiles are drawn in `template.svg` in the header
picture's colours, with the two projects' marks in white.
