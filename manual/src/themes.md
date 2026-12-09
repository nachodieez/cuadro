# Themes

datasight comes with 9 colour themes, and you can [add your own](#your-own-theme):

| Name | Theme |
|---|---|
| `mocha` *(default)* | Catppuccin Mocha |
| `latte` | Catppuccin Latte (light) |
| `frappe` | Catppuccin Frappé |
| `macchiato` | Catppuccin Macchiato |
| `gruvbox-dark` | Gruvbox Dark |
| `nord` | Nord |
| `dracula` | Dracula |
| `solarized-dark` | Solarized Dark |
| `tokyo-night` | Tokyo Night |

## Try them live

Press <kbd>T</kbd>. Move with <kbd>j</kbd> / <kbd>k</kbd> and the screen changes as you
go. <kbd>Enter</kbd> keeps the theme for next time too. <kbd>Esc</kbd> puts back the
one you had.

## Set one from the command line

```bash
datasight --theme nord sales.csv
DATASIGHT_THEME=dracula datasight sales.csv
```

## Your own theme

A theme is a small text file with 16 colours, in the [Base16](https://github.com/tinted-theming/home)
layout that most editor and terminal themes are published in. Save it as
`<name>.toml` in the themes folder:

| System | Folder |
|---|---|
| Linux | `~/.config/datasight/themes/` |
| macOS | `~/Library/Application Support/datasight/themes/` |
| Windows | `%APPDATA%\datasight\themes\` |

The file name is the theme's name. This one, saved as `flexoki-dark.toml`, is
[Flexoki](https://stephango.com/flexoki) Dark:

```toml
name = "Flexoki Dark"   # shown in the picker; optional

base00 = "#100f0f"   # background
base01 = "#1c1b1a"   # bars and popups
base02 = "#282726"   # selection
base03 = "#575653"   # borders, empty cells
base04 = "#878580"   # dimmed text
base05 = "#cecdc3"   # text
base06 = "#e6e4d9"
base07 = "#fffcf0"
base08 = "#d14d41"   # errors
base09 = "#da702c"
base0A = "#d0a215"   # warnings
base0B = "#879a39"   # success
base0C = "#3aa99f"   # headings
base0D = "#4385be"   # accent
base0E = "#8b7ec8"
base0F = "#ce5d97"
```

`base09` to `base0E` are also the chart colours. `base06`, `base07` and `base0F`
are not used yet, but all 16 must be there.

From then on the theme is in the <kbd>T</kbd> picker and works by name:

```bash
datasight --theme flexoki-dark sales.csv
```

A file with the name of a built-in theme, such as `nord.toml`, replaces it. A
file datasight can't read is skipped, with a warning when it starts.

To use a theme file that lives somewhere else, give its path instead of a name:

```bash
datasight --theme ~/dotfiles/flexoki-dark.toml sales.csv
DATASIGHT_THEME=~/dotfiles/flexoki-dark.toml datasight sales.csv
```

A Base16 scheme you find online is usually YAML. Copy its `base00` … `base0F`
lines and change `:` to `=`; the `#` in front of a colour is optional, and the
colours may also sit under a `[palette]` heading.

## Which one wins

If you set more than one, the first in this list is used:

1. `--theme`
2. `DATASIGHT_THEME`
3. The theme you last kept with <kbd>T</kbd>, saved in `state.toml` next to the themes folder
4. `mocha`
