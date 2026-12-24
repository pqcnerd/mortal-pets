#!/usr/bin/env python3
"""Turn mortal-pet's coloured terminal output into an SVG, for the README.

    FORCE_COLOR=1 mortal-pet status | python3 docs/ansi2svg.py > docs/pixel.svg

Block and dot glyphs are drawn as shapes rather than text, so the picture does
not depend on which monospace font the viewer has.
"""
import re
import sys
from html import escape

CELL_W, CELL_H, PAD = 9.0, 19.0, 18.0
BACKGROUND, FOREGROUND = "#17171c", "#d6d6dc"


def xterm(n):
    if n < 16:
        basic = ["000000", "cd0000", "00cd00", "cdcd00", "0000ee", "cd00cd", "00cdcd", "e5e5e5",
                 "7f7f7f", "ff0000", "00ff00", "ffff00", "5c5cff", "ff00ff", "00ffff", "ffffff"]
        return "#" + basic[n]
    if n < 232:
        n -= 16
        level = lambda v: 0 if v == 0 else 55 + 40 * v
        return "#%02x%02x%02x" % (level(n // 36), level(n // 6 % 6), level(n % 6))
    grey = 8 + 10 * (n - 232)
    return "#%02x%02x%02x" % (grey, grey, grey)


def cells(text):
    """Yield (row, column, char, fg, bg, bold, dim) for every visible character."""
    for row, line in enumerate(text.rstrip("\n").split("\n")):
        fg = bg = None
        bold = dim = False
        column = 0
        for code, char in re.findall(r"\x1b\[([0-9;]*)m|(.)", line):
            if char:
                yield row, column, char, fg, bg, bold, dim
                column += 1
                continue
            params = [int(p) for p in code.split(";") if p] or [0]
            while params:
                p = params.pop(0)
                if p == 0:
                    fg = bg = None
                    bold = dim = False
                elif p == 1:
                    bold = True
                elif p == 2:
                    dim = True
                elif p in (38, 48) and params[:1] == [5]:
                    colour = xterm(params[1])
                    params = params[2:]
                    if p == 38:
                        fg = colour
                    else:
                        bg = colour


def main():
    drawn = list(cells(sys.stdin.read()))
    rows = max(c[0] for c in drawn) + 1
    columns = max(max(c[1] for c in drawn) + 1, 70)
    width, height = columns * CELL_W + 2 * PAD, rows * CELL_H + 2 * PAD
    out = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width:g} {height:g}" width="{width:g}" '
        f'font-family="ui-monospace, SFMono-Regular, Menlo, Consolas, \'DejaVu Sans Mono\', monospace" font-size="15">',
        f'<rect width="100%" height="100%" rx="10" fill="{BACKGROUND}"/>',
    ]
    for row, column, char, fg, bg, bold, dim in drawn:
        x, y = PAD + column * CELL_W, PAD + row * CELL_H
        colour = fg or FOREGROUND
        opacity = ' opacity="0.55"' if dim else ""
        if char == "▀":
            out.append(f'<rect x="{x:g}" y="{y:g}" width="{CELL_W - 1:g}" height="{CELL_H / 2 - 1:g}" fill="{colour}"/>')
            out.append(f'<rect x="{x:g}" y="{y + CELL_H / 2:g}" width="{CELL_W - 1:g}" height="{CELL_H / 2 - 1:g}" fill="{bg or colour}"/>')
        elif char == "■":
            out.append(f'<rect x="{x:g}" y="{y + 5:g}" width="{CELL_W - 1:g}" height="{CELL_W - 1:g}" fill="{colour}"/>')
        elif char in "●○":
            fill = colour if char == "●" else "none"
            out.append(f'<circle cx="{x + CELL_W / 2:g}" cy="{y + CELL_H / 2:g}" r="3.2" fill="{fill}" stroke="{colour}"{opacity}/>')
        elif char != " ":
            weight = ' font-weight="bold"' if bold else ""
            out.append(f'<text x="{x:g}" y="{y + 14:g}" fill="{colour}"{weight}{opacity}>{escape(char)}</text>')
    out.append("</svg>")
    print("\n".join(out))


if __name__ == "__main__":
    main()
