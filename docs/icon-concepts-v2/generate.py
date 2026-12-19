#!/usr/bin/env python3
"""Generate 20 single-subject, dark package-manager icon concepts (256x256 SVG)."""
import json, math, os, sys

OUT = sys.argv[1]
os.makedirs(OUT, exist_ok=True)

PAL = {
    "iris":    dict(a="#7278fe", b="#c688d6", c="#a85eea", t1="#18183c", t2="#0b0c18", hi="#eaebff", dk="#1c163b"),
    "ember":   dict(a="#ff8a3d", b="#ffc46b", c="#e2553a", t1="#2a1610", t2="#120907", hi="#fff0e0", dk="#3a1a10"),
    "teal":    dict(a="#2fd4c4", b="#8af2dc", c="#1a8fd0", t1="#0f2428", t2="#070f12", hi="#e0fffa", dk="#0c2a30"),
    "gold":    dict(a="#e8b64c", b="#ffe09a", c="#b9782a", t1="#221a0e", t2="#0e0a05", hi="#fff6dc", dk="#33240e"),
    "crimson": dict(a="#ff4f6d", b="#ff9aa8", c="#c42a55", t1="#26101a", t2="#10070b", hi="#ffe6ea", dk="#3a1220"),
    "mint":    dict(a="#5ee08a", b="#c0f5a6", c="#26a466", t1="#0f2216", t2="#060f09", hi="#e8ffe8", dk="#10301c"),
    "sky":     dict(a="#5aa8ff", b="#a6d8ff", c="#3a5cf0", t1="#0f1a2e", t2="#070c16", hi="#e6f2ff", dk="#10223e"),
    "magenta": dict(a="#e05cff", b="#ff9ae8", c="#8a46ff", t1="#22102c", t2="#0e0614", hi="#fbe6ff", dk="#2e1240"),
    "steel":   dict(a="#8f9ab0", b="#e2e8f0", c="#5c667a", t1="#1a1d24", t2="#0b0c10", hi="#f4f6fa", dk="#20242c"),
}

def P(*pts):
    return " ".join(f"{x:.1f},{y:.1f}" for x, y in pts)

def at(**kw):
    return " ".join(f'{k.rstrip("_").replace("_", "-")}="{v}"' for k, v in kw.items())

def poly(pts, **kw):
    return f'<polygon points="{P(*pts)}" {at(**kw)}/>'

def path(d, **kw):
    return f'<path d="{d}" {at(**kw)}/>'

def add(p, q, s=1):
    return (p[0] + q[0] * s, p[1] + q[1] * s)

def lerp(p, q, t):
    return (p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t)

def box(ox, oy, a, b, h):
    T = (ox, oy); R = (ox + a, oy + a / 2); L = (ox - b, oy + b / 2)
    F = (ox + a - b, oy + (a + b) / 2)
    d = (0, h)
    return dict(T=T, R=R, L=L, F=F, Lb=add(L, d), Fb=add(F, d), Rb=add(R, d), Tb=add(T, d))

def shaded_box(k, top, left, right, edge, sw=3, hl=True):
    s = []
    s.append(poly([k["L"], k["F"], k["Fb"], k["Lb"]], fill=left))
    s.append(poly([k["L"], k["F"], k["Fb"], k["Lb"]], fill="#000", fill_opacity=".34"))
    s.append(poly([k["F"], k["R"], k["Rb"], k["Fb"]], fill=right))
    s.append(poly([k["F"], k["R"], k["Rb"], k["Fb"]], fill="#000", fill_opacity=".12"))
    s.append(poly([k["T"], k["R"], k["F"], k["L"]], fill=top))
    s.append(poly([k["T"], k["R"], k["Rb"], k["Fb"], k["Lb"], k["L"]], fill="none", stroke=edge,
                  stroke_width=sw, stroke_linejoin="round"))
    s.append(path(f"M{P(k['L'])} L{P(k['F'])} L{P(k['R'])} M{P(k['F'])} L{P(k['Fb'])}", fill="none",
                  stroke=edge, stroke_width=sw * .8, stroke_linejoin="round"))
    if hl:
        s.append(path(f"M{P(lerp(k['L'], k['T'], .06))} L{P(k['T'])} L{P(lerp(k['T'], k['R'], .94))}",
                      fill="none", stroke="#fff", stroke_opacity=".55", stroke_width="1.6", stroke_linecap="round"))
        s.append(path(f"M{P(add(k['F'], (0, 4)))} L{P(add(k['Fb'], (0, -4)))}", fill="none", stroke="#fff",
                      stroke_opacity=".22", stroke_width="1.6", stroke_linecap="round"))
    return "".join(s)

def shadow(cx=128, cy=214, rx=78, ry=14, op=".5"):
    return f'<ellipse cx="{cx}" cy="{cy}" rx="{rx}" ry="{ry}" fill="url(#shadow)" opacity="{op}"/>'

def sparkle(x, y, r, color, op=".9"):
    q = r * .28
    return path(f"M{x} {y-r} Q{x+q} {y-q} {x+r} {y} Q{x+q} {y+q} {x} {y+r} Q{x-q} {y+q} {x-r} {y} Q{x-q} {y-q} {x} {y-r}Z",
                fill=color, opacity=op)

def frame(p, body, extra_defs=""):
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256">
  <defs>
    <linearGradient id="tile" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{p['t1']}"/><stop offset="1" stop-color="{p['t2']}"/></linearGradient>
    <radialGradient id="glow" cx=".5" cy=".34" r=".72"><stop offset="0" stop-color="{p['a']}" stop-opacity=".30"/><stop offset="1" stop-color="{p['a']}" stop-opacity="0"/></radialGradient>
    <radialGradient id="shadow" cx=".5" cy=".5" r=".5"><stop offset="0" stop-color="#000" stop-opacity=".9"/><stop offset="1" stop-color="#000" stop-opacity="0"/></radialGradient>
    <linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{p['b']}"/><stop offset=".5" stop-color="{p['a']}"/><stop offset="1" stop-color="{p['c']}"/></linearGradient>
    <linearGradient id="gv" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{p['b']}"/><stop offset="1" stop-color="{p['a']}"/></linearGradient>
    <linearGradient id="gh" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="{p['hi']}"/><stop offset=".5" stop-color="{p['b']}"/><stop offset="1" stop-color="{p['a']}"/></linearGradient>
    <linearGradient id="metal" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="{p['c']}"/><stop offset=".35" stop-color="{p['hi']}"/><stop offset=".6" stop-color="{p['b']}"/><stop offset="1" stop-color="{p['c']}"/></linearGradient>
    <filter id="blur" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="6"/></filter>
    <clipPath id="clip"><rect x="8" y="8" width="240" height="240" rx="56"/></clipPath>
    {extra_defs}
  </defs>
  <rect x="8" y="8" width="240" height="240" rx="56" fill="url(#tile)"/>
  <rect x="8" y="8" width="240" height="240" rx="56" fill="url(#glow)"/>
  <g clip-path="url(#clip)">
{body}
  </g>
  <rect x="9" y="9" width="238" height="238" rx="55" fill="none" stroke="#fff" stroke-opacity=".09" stroke-width="2"/>
</svg>
'''

ICONS = []
def icon(id_, title, pal, blurb):
    def deco(fn):
        ICONS.append((id_, title, pal, blurb, fn))
        return fn
    return deco

# 01 ---------------------------------------------------------------------------------
@icon("01", "Taped Crate", "gold", "One isometric carton, sealed with a strip of tape and a shipping label.")
def crate(p):
    k = box(128, 56, 72, 72, 76)
    s = [shadow(rx=84, ry=16), shaded_box(k, "url(#gv)", p["c"], p["a"], p["dk"], 3.5)]
    tape = [(102, 69), (174, 105), (154, 115), (82, 79)]
    s.append(poly(tape, fill=p["hi"], fill_opacity=".55"))
    s.append(poly([(174, 105), (174, 181), (154, 191), (154, 115)], fill=p["hi"], fill_opacity=".35"))
    s.append(path("M82 79 L154 115 L154 191 M102 69 L174 105 L174 181", fill="none", stroke=p["dk"], stroke_opacity=".5", stroke_width="1.5"))
    # label on the left face
    s.append(poly([(70, 119), (112, 140), (112, 166), (70, 145)], fill=p["hi"], fill_opacity=".85", stroke=p["dk"], stroke_width="2"))
    for i, ln in enumerate([(76, 128, 104, 142), (76, 135, 98, 146), (76, 142, 106, 157)]):
        s.append(f'<line x1="{ln[0]}" y1="{ln[1]}" x2="{ln[2]}" y2="{ln[3]}" stroke="{p["dk"]}" stroke-width="2.5" stroke-linecap="round" opacity="{.8 - i*.15}"/>')
    # this-way-up arrows on the right face
    for x in (182, 192):
        y = 150 - (x - 128) / 2 + 40
        s.append(path(f"M{x} {y+12} V{y} M{x-4} {y+5} L{x} {y} L{x+4} {y+3}", fill="none", stroke=p["dk"], stroke_width="2.2", stroke_linecap="round", stroke_linejoin="round", opacity=".7"))
    return "\n".join(s)

# 02 ---------------------------------------------------------------------------------
@icon("02", "Open Box", "iris", "A box with its flaps thrown open and light spilling out of it.")
def openbox(p):
    k = box(128, 96, 60, 60, 56)
    T, R, F, L = k["T"], k["R"], k["F"], k["L"]
    defs = f'''<linearGradient id="ray" x1="0" y1="1" x2="0" y2="0"><stop offset="0" stop-color="{p['hi']}" stop-opacity=".75"/><stop offset="1" stop-color="{p['b']}" stop-opacity="0"/></linearGradient>
    <radialGradient id="inner" cx=".5" cy=".55" r=".6"><stop offset="0" stop-color="{p['hi']}"/><stop offset=".35" stop-color="{p['b']}"/><stop offset="1" stop-color="{p['c']}" stop-opacity=".2"/></radialGradient>
    <clipPath id="mouth"><polygon points="{P(T, R, F, L)}"/></clipPath>'''
    s = [shadow(rx=80)]
    # back flaps (inside surfaces face us)
    s.append(poly([L, T, (112, 60), (52, 90)], fill=p["c"], stroke=p["dk"], stroke_width="3", stroke_linejoin="round"))
    s.append(poly([L, T, (112, 60), (52, 90)], fill="#000", fill_opacity=".3"))
    s.append(poly([T, R, (204, 92), (144, 60)], fill=p["a"], stroke=p["dk"], stroke_width="3", stroke_linejoin="round"))
    s.append(poly([T, R, (204, 92), (144, 60)], fill="#000", fill_opacity=".15"))
    s.append(shaded_box(k, p["dk"], p["c"], p["a"], p["dk"], 3.5, hl=False))
    s.append(f'<g clip-path="url(#mouth)"><polygon points="{P(T,R,F,L)}" fill="url(#inner)"/>'
             f'<polygon points="{P(L,T,R,add(R,(0,30)),add(T,(0,30)),add(L,(0,30)))}" fill="#fff" fill-opacity=".12"/></g>')
    # light rays
    cx, cy = 128, 120
    for ang, wd in [(-62, 9), (-78, 11), (-90, 14), (-102, 11), (-118, 9)]:
        a1, a2 = math.radians(ang - wd / 2), math.radians(ang + wd / 2)
        r = 110
        s.append(poly([(cx - 14 * math.cos(math.radians(ang + 90)), cy), (cx + r * math.cos(a1), cy + r * math.sin(a1)),
                       (cx + r * math.cos(a2), cy + r * math.sin(a2)), (cx + 14 * math.cos(math.radians(ang + 90)), cy)],
                      fill="url(#ray)", opacity=".55"))
    s.append(f'<ellipse cx="128" cy="118" rx="40" ry="16" fill="{p["hi"]}" opacity=".5" filter="url(#blur)"/>')
    # front flaps folded down over the walls
    s.append(poly([L, F, (106, 170), (44, 138)], fill=p["c"], stroke=p["dk"], stroke_width="3", stroke_linejoin="round"))
    s.append(poly([L, F, (106, 170), (44, 138)], fill="#fff", fill_opacity=".1"))
    s.append(poly([F, R, (212, 138), (150, 170)], fill=p["a"], stroke=p["dk"], stroke_width="3", stroke_linejoin="round"))
    s.append(poly([F, R, (212, 138), (150, 170)], fill="#fff", fill_opacity=".14"))
    s.append(path(f"M{P(L)} L{P(F)} L{P(R)}", fill="none", stroke=p["hi"], stroke_opacity=".6", stroke_width="1.6"))
    s += [sparkle(92, 50, 7, p["hi"]), sparkle(170, 42, 5, p["hi"], ".7"), sparkle(150, 26, 3.5, p["b"], ".7")]
    return defs, "\n".join(s)

# 03 ---------------------------------------------------------------------------------
@icon("03", "Tower", "teal", "Three cartons stacked smallest on top: dependencies, layered.")
def stack(p):
    s = [shadow(rx=76)]
    sizes = [(56, 40, p["c"]), (44, 34, p["a"]), (32, 28, p["b"])]
    y_bot = 206; tops = []
    w, h, _ = sizes[0]; ty = y_bot - w - h; tops.append(ty)
    for i in range(1, 3):
        pw = sizes[i - 1][0]; w, h, _ = sizes[i]
        center = tops[-1] + pw / 2
        tops.append(center - h - w / 2)
    for (w, h, col), ty in zip(sizes, tops):
        k = box(128, ty, w, w, h)
        s.append(shaded_box(k, p["hi"] if col == p["b"] else p["b"], col, col, p["dk"], 3))
        # label band around the left & right faces
        y1 = h * .35; y2 = h * .6
        s.append(poly([add(k["L"], (0, y1)), add(k["F"], (0, y1)), add(k["F"], (0, y2)), add(k["L"], (0, y2))], fill=p["dk"], fill_opacity=".45"))
        s.append(poly([add(k["F"], (0, y1)), add(k["R"], (0, y1)), add(k["R"], (0, y2)), add(k["F"], (0, y2))], fill=p["dk"], fill_opacity=".3"))
    s += [sparkle(186, 64, 6, p["hi"], ".8"), sparkle(72, 78, 4, p["b"], ".6")]
    return "\n".join(s)

# 04 ---------------------------------------------------------------------------------
@icon("04", "Parcel", "ember", "A paper parcel tied with twine, finished with a bow on top.")
def parcel(p):
    k = box(128, 74, 70, 70, 50)
    s = [shadow(rx=84), shaded_box(k, "url(#gv)", p["c"], p["a"], p["dk"], 3.5)]
    # paper creases
    s.append(path("M70 112 L84 104 M186 112 L172 104", stroke=p["dk"], stroke_opacity=".35", stroke_width="1.5", fill="none"))
    tw = "M93 91.5 L163 126.5 V176.5 M163 91.5 L93 126.5 V176.5"
    s.append(path(tw, fill="none", stroke=p["dk"], stroke_width="7", stroke_linecap="round", stroke_linejoin="round"))
    s.append(path(tw, fill="none", stroke=p["hi"], stroke_width="3.5", stroke_linecap="round", stroke_linejoin="round"))
    s.append(path(tw, fill="none", stroke=p["c"], stroke_width="3.5", stroke_dasharray="2 3", opacity=".5"))
    # bow
    bx, by = 128, 109
    for sgn in (-1, 1):
        d = f"M{bx} {by} C{bx+sgn*10} {by-26} {bx+sgn*38} {by-22} {bx+sgn*30} {by-6} C{bx+sgn*24} {by+4} {bx+sgn*8} {by+2} {bx} {by}Z"
        s.append(path(d, fill=p["hi"], stroke=p["dk"], stroke_width="3", stroke_linejoin="round"))
        s.append(path(f"M{bx+sgn*6} {by-4} C{bx+sgn*14} {by-16} {bx+sgn*26} {by-14} {bx+sgn*26} {by-8}", fill="none", stroke=p["c"], stroke_width="2", opacity=".6"))
        s.append(path(f"M{bx} {by+2} Q{bx+sgn*8} {by+14} {bx+sgn*16} {by+26}", fill="none", stroke=p["dk"], stroke_width="6.5", stroke_linecap="round"))
        s.append(path(f"M{bx} {by+2} Q{bx+sgn*8} {by+14} {bx+sgn*16} {by+26}", fill="none", stroke=p["hi"], stroke_width="3", stroke_linecap="round"))
    s.append(f'<ellipse cx="{bx}" cy="{by}" rx="7" ry="5.5" fill="{p["hi"]}" stroke="{p["dk"]}" stroke-width="3"/>')
    # stamp on the right face
    s.append(poly([(176, 140), (190, 133), (190, 149), (176, 156)], fill=p["hi"], fill_opacity=".75", stroke=p["dk"], stroke_width="1.5", stroke_dasharray="2 1.5"))
    return "\n".join(s)

# 05 ---------------------------------------------------------------------------------
@icon("05", "Container", "crimson", "A corrugated shipping container with locking-bar doors.")
def container(p):
    k = box(100, 62, 100, 44, 56)
    s = [shadow(rx=92, cy=210), shaded_box(k, "url(#gv)", p["a"], p["c"], p["dk"], 3.5)]
    # corrugation on the long (left) face
    for i in range(1, 12):
        x = 56 + i * 100 / 12
        ytop = 84 + (x - 56) / 2 + 4
        s.append(f'<line x1="{x:.1f}" y1="{ytop:.1f}" x2="{x:.1f}" y2="{ytop+48:.1f}" stroke="{"#fff" if i % 2 else "#000"}" stroke-opacity="{.18 if i % 2 else .3}" stroke-width="3"/>')
    # doors on the short (right) face
    def yt(x): return 134 - (x - 156) / 2
    s.append(f'<line x1="178" y1="{yt(178):.1f}" x2="178" y2="{yt(178)+56:.1f}" stroke="{p["dk"]}" stroke-width="2.5"/>')
    for x in (163, 171, 185, 193):
        s.append(f'<line x1="{x}" y1="{yt(x)+6:.1f}" x2="{x}" y2="{yt(x)+50:.1f}" stroke="{p["hi"]}" stroke-width="2.4" stroke-linecap="round" opacity=".8"/>')
        s.append(f'<rect x="{x-2.5}" y="{yt(x)+26:.1f}" width="5" height="5" rx="1" fill="{p["dk"]}"/>')
    # roof ribs
    for t in (.25, .5, .75):
        a = lerp(k["T"], k["R"], t); b = lerp(k["L"], k["F"], t)
        s.append(path(f"M{P(a)} L{P(b)}", stroke=p["dk"], stroke_opacity=".35", stroke_width="1.5"))
    # corner castings
    for c in ("L", "F", "R", "Lb", "Fb", "Rb"):
        x, y = k[c]
        s.append(f'<rect x="{x-3.5:.1f}" y="{y-3.5:.1f}" width="7" height="7" rx="1.5" fill="{p["dk"]}"/>')
    return "\n".join(s)

# 06 ---------------------------------------------------------------------------------
@icon("06", "Hex Emblem", "sky", "A solid cube set inside a riveted hexagonal ring, like a badge.")
def hexbadge(p):
    def hexpts(r, cx=128, cy=128):
        return [(cx + r * math.cos(math.radians(-90 + 60 * i)), cy + r * math.sin(math.radians(-90 + 60 * i))) for i in range(6)]
    s = []
    o = hexpts(96)
    s.append(poly(o, fill="none", stroke=p["dk"], stroke_width="16", stroke_linejoin="round"))
    s.append(poly(o, fill="none", stroke="url(#g)", stroke_width="11", stroke_linejoin="round"))
    s.append(poly(hexpts(100), fill="none", stroke="#fff", stroke_opacity=".25", stroke_width="1.5", stroke_linejoin="round"))
    s.append(poly(hexpts(84), fill=p["dk"], fill_opacity=".55", stroke="#000", stroke_opacity=".35", stroke_width="2", stroke_linejoin="round"))
    for x, y in o:
        s.append(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="4.5" fill="{p["hi"]}" stroke="{p["dk"]}" stroke-width="2"/>')
    h = hexpts(58)
    top, ur, lr, bot, ll, ul = h; C = (128, 128)
    s.append(poly([top, ur, C, ul], fill="url(#gv)"))
    s.append(poly([ul, C, bot, ll], fill=p["c"]))
    s.append(poly([ul, C, bot, ll], fill="#000", fill_opacity=".3"))
    s.append(poly([C, ur, lr, bot], fill=p["a"]))
    s.append(poly([C, ur, lr, bot], fill="#000", fill_opacity=".1"))
    s.append(poly(h, fill="none", stroke=p["dk"], stroke_width="3.5", stroke_linejoin="round"))
    s.append(path(f"M{P(ul)} L{P(C)} L{P(ur)} M{P(C)} L{P(bot)}", fill="none", stroke=p["dk"], stroke_width="3"))
    s.append(path(f"M{P(lerp(ul,top,.08))} L{P(top)} L{P(lerp(top,ur,.92))}", fill="none", stroke="#fff", stroke_opacity=".6", stroke_width="1.6"))
    # inset seam on the top face
    s.append(poly([lerp(top, C, .25), lerp(ur, ul, .4), lerp(C, top, .25), lerp(ul, ur, .4)], fill="none", stroke=p["hi"], stroke_opacity=".55", stroke_width="1.5"))
    return "\n".join(s)

# 07 ---------------------------------------------------------------------------------
@icon("07", "Wire Cube", "magenta", "A wireframe cube with glowing nodes: a dependency graph made solid.")
def wirecube(p):
    k = box(128, 58, 64, 64, 76)
    defs = f'''<radialGradient id="core" cx=".5" cy=".5" r=".5"><stop offset="0" stop-color="#fff"/><stop offset=".4" stop-color="{p['b']}"/><stop offset="1" stop-color="{p['a']}" stop-opacity="0"/></radialGradient>'''
    s = [shadow(rx=74, op=".35")]
    T, R, F, L, Tb, Lb, Fb, Rb = (k[n] for n in ("T", "R", "F", "L", "Tb", "Lb", "Fb", "Rb"))
    C = lerp(T, Fb, .5)
    for f, op in [([L, F, Fb, Lb], ".14"), ([F, R, Rb, Fb], ".09"), ([T, R, F, L], ".2")]:
        s.append(poly(f, fill=p["a"], fill_opacity=op))
    s.append(path(f"M{P(T)} L{P(Tb)} M{P(Lb)} L{P(Tb)} L{P(Rb)}", fill="none", stroke=p["b"], stroke_width="2.5", stroke_dasharray="5 5", opacity=".5"))
    for v in (T, R, F, L, Tb, Lb, Fb, Rb):
        s.append(path(f"M{P(C)} L{P(v)}", stroke=p["b"], stroke_width="1.2", opacity=".35"))
    edges = f"M{P(T)} L{P(R)} L{P(F)} L{P(L)} Z M{P(L)} L{P(Lb)} L{P(Fb)} L{P(Rb)} L{P(R)} M{P(F)} L{P(Fb)}"
    s.append(path(edges, fill="none", stroke=p["a"], stroke_width="10", stroke_linejoin="round", opacity=".35", filter="url(#blur)"))
    s.append(path(edges, fill="none", stroke="url(#g)", stroke_width="5", stroke_linejoin="round", stroke_linecap="round"))
    s.append(path(edges, fill="none", stroke="#fff", stroke_width="1.2", stroke_linejoin="round", opacity=".55"))
    s.append(f'<circle cx="{C[0]}" cy="{C[1]}" r="22" fill="url(#core)"/>')
    for v in (T, R, F, L, Lb, Fb, Rb):
        s.append(f'<circle cx="{v[0]:.1f}" cy="{v[1]:.1f}" r="9" fill="{p["a"]}" opacity=".35"/>')
        s.append(f'<circle cx="{v[0]:.1f}" cy="{v[1]:.1f}" r="5.5" fill="{p["hi"]}" stroke="{p["dk"]}" stroke-width="2"/>')
    s.append(f'<circle cx="{Tb[0]:.1f}" cy="{Tb[1]:.1f}" r="4" fill="{p["b"]}" opacity=".6"/>')
    return defs, "\n".join(s)

# 08 ---------------------------------------------------------------------------------
@icon("08", "Layers", "iris", "Three slabs stacked with space between them, the top one lit.")
def layers(p):
    s = [shadow(rx=84, cy=212, op=".4")]
    w, hh, th = 82, 41, 9
    for i, (cy, top, side) in enumerate([(166, p["c"], p["dk"]), (130, p["a"], p["c"]), (94, "url(#gh)", p["a"])]):
        T, R, F, L = (128, cy - hh), (128 + w, cy), (128, cy + hh), (128 - w, cy)
        d = (0, th)
        s.append(poly([L, F, add(F, d), add(L, d)], fill=side))
        s.append(poly([L, F, add(F, d), add(L, d)], fill="#000", fill_opacity=".35"))
        s.append(poly([F, R, add(R, d), add(F, d)], fill=side))
        s.append(poly([F, R, add(R, d), add(F, d)], fill="#000", fill_opacity=".15"))
        s.append(poly([T, R, F, L], fill=top, opacity="1" if i == 2 else ".92"))
        s.append(poly([T, R, add(R, d), add(F, d), add(L, d), L], fill="none", stroke=p["dk"], stroke_width="3", stroke_linejoin="round"))
        s.append(path(f"M{P(L)} L{P(T)} L{P(R)}", fill="none", stroke="#fff", stroke_opacity=".5" if i == 2 else ".25", stroke_width="1.6"))
        if i == 2:
            s.append(poly([(128, cy - 22), (172, cy), (128, cy + 22), (84, cy)], fill="none", stroke=p["dk"], stroke_opacity=".35", stroke_width="2.5"))
            s.append(poly([(128, cy - 22), (172, cy), (128, cy + 22), (84, cy)], fill="#fff", fill_opacity=".18"))
    return "\n".join(s)

# 09 ---------------------------------------------------------------------------------
@icon("09", "Cluster", "mint", "A cube of 27 blocks with one being lifted out.")
def cluster(p):
    k = box(128, 64, 66, 66, 66)
    s = [shadow(rx=82)]
    g = .09
    def tiles(O, u, v, fill, shade, skip=None):
        out = []
        for i in range(3):
            for j in range(3):
                q = [add(add(O, u, (i + g) / 3), v, (j + g) / 3), add(add(O, u, (i + 1 - g) / 3), v, (j + g) / 3),
                     add(add(O, u, (i + 1 - g) / 3), v, (j + 1 - g) / 3), add(add(O, u, (i + g) / 3), v, (j + 1 - g) / 3)]
                if skip == (i, j):
                    out.append(poly(q, fill="#000", fill_opacity=".55", stroke=p["a"], stroke_width="1.2", stroke_opacity=".6"))
                    continue
                out.append(poly(q, fill=fill))
                if shade:
                    out.append(poly(q, fill="#000", fill_opacity=shade))
                out.append(path(f"M{P(q[3])} L{P(q[0])} L{P(q[1])}", fill="none", stroke="#fff", stroke_opacity=".35", stroke_width="1.2"))
        return "".join(out)
    T, R, F, L, Lb, Fb, Rb = (k[n] for n in ("T", "R", "F", "L", "Lb", "Fb", "Rb"))
    s.append(poly([T, R, Rb, Fb, Lb, L], fill=p["dk"], stroke=p["dk"], stroke_width="6", stroke_linejoin="round"))
    s.append(tiles(T, (L[0] - T[0], L[1] - T[1]), (R[0] - T[0], R[1] - T[1]), p["b"], None, skip=(1, 1)))
    s.append(tiles(L, (F[0] - L[0], F[1] - L[1]), (0, 66), p["c"], ".3"))
    s.append(tiles(F, (R[0] - F[0], R[1] - F[1]), (0, 66), p["a"], ".1"))
    # lifted block from the top centre
    u = ((L[0] - T[0]) / 3, (L[1] - T[1]) / 3); v = ((R[0] - T[0]) / 3, (R[1] - T[1]) / 3)
    o = add(add(T, u), v)
    bt = add(o, (0, -30)); bb = box(bt[0], bt[1], 22, 22, 18)
    s.append(f'<ellipse cx="128" cy="{o[1]+22:.1f}" rx="20" ry="9" fill="{p["a"]}" opacity=".55" filter="url(#blur)"/>')
    s.append(shaded_box(bb, p["hi"], p["c"], p["a"], p["dk"], 2.5))
    s.append(path(f"M{P(add(bb['Lb'],(0,8)))} V{bb['Lb'][1]+16:.1f} M{P(add(bb['Rb'],(0,8)))} V{bb['Rb'][1]+16:.1f}", stroke=p["b"], stroke_width="2", stroke_linecap="round", opacity=".7"))
    return "\n".join(s)

# 10 ---------------------------------------------------------------------------------
@icon("10", "Install Tray", "sky", "A heavy bevelled arrow dropping into an open tray.")
def tray(p):
    s = []
    s.append(f'<ellipse cx="128" cy="186" rx="52" ry="12" fill="{p["a"]}" opacity=".6" filter="url(#blur)"/>')
    tr = "M54 132 V180 Q54 204 78 204 H178 Q202 204 202 180 V132"
    s.append(path(tr, fill="none", stroke=p["dk"], stroke_width="24", stroke_linecap="round", stroke_linejoin="round"))
    s.append(path(tr, fill="none", stroke="url(#gh)", stroke_width="17", stroke_linecap="round", stroke_linejoin="round"))
    s.append(path("M48 134 V180 Q48 210 78 210 H178 Q208 210 208 180 V134", fill="none", stroke="#fff", stroke_opacity=".25", stroke_width="1.5"))
    s.append(path("M64 134 V176 Q64 194 82 194 H174 Q192 194 192 176 V134", fill="none", stroke="#000", stroke_opacity=".3", stroke_width="2"))
    arrow = "M110 44 H146 Q152 44 152 50 V104 H176 Q184 104 178 111 L134 160 Q128 166 122 160 L78 111 Q72 104 80 104 H104 V50 Q104 44 110 44Z"
    s.append(path(arrow, fill=p["dk"], stroke=p["dk"], stroke_width="8", stroke_linejoin="round"))
    s.append(path(arrow, fill="url(#gv)"))
    s.append(f'<path d="{arrow}" fill="#000" fill-opacity=".22" clip-path="url(#rhalf)"/>')
    s.append(path("M106 52 V104 M82 109 L126 157", fill="none", stroke="#fff", stroke_opacity=".55", stroke_width="2", stroke_linecap="round"))
    defs = '<clipPath id="rhalf"><rect x="128" y="0" width="128" height="256"/></clipPath>'
    s += [sparkle(186, 64, 6, p["hi"], ".8"), sparkle(70, 76, 4, p["b"], ".6")]
    return defs, "\n".join(s)

# 11 ---------------------------------------------------------------------------------
@icon("11", "Cog", "steel", "A machined gear with a download chevron cut through its hub.")
def cog(p):
    n, ro, ri = 10, 94, 76
    pts = []
    for i in range(n):
        a = 2 * math.pi * i / n - math.pi / 2
        for da, r in [(-.17, ri), (-.11, ro), (.11, ro), (.17, ri)]:
            pts.append((128 + r * math.cos(a + da), 128 + r * math.sin(a + da)))
    d = "M" + " L".join(P(q) for q in pts) + "Z"
    s = [path(d, fill=p["dk"], stroke=p["dk"], stroke_width="8", stroke_linejoin="round"),
         path(d, fill="url(#g)", stroke="#fff", stroke_opacity=".25", stroke_width="1.5", stroke_linejoin="round")]
    s.append(f'<circle cx="128" cy="128" r="62" fill="none" stroke="#000" stroke-opacity=".3" stroke-width="4"/>')
    s.append(f'<circle cx="128" cy="128" r="58" fill="none" stroke="#fff" stroke-opacity=".3" stroke-width="1.5"/>')
    for i in range(6):
        a = 2 * math.pi * i / 6 + math.pi / 6
        x, y = 128 + 48 * math.cos(a), 128 + 48 * math.sin(a)
        s.append(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="5" fill="{p["dk"]}"/><circle cx="{x-1:.1f}" cy="{y-1:.1f}" r="3" fill="{p["hi"]}" opacity=".7"/>')
    s.append(f'<circle cx="128" cy="128" r="34" fill="{p["t2"]}" stroke="{p["dk"]}" stroke-width="4"/>')
    s.append(f'<circle cx="128" cy="128" r="34" fill="url(#glow)"/>')
    s.append(path("M128 108 V146 M114 134 L128 148 L142 134", fill="none", stroke="#ff9a52", stroke_width="7", stroke_linecap="round", stroke_linejoin="round"))
    return "\n".join(s)

# 12 ---------------------------------------------------------------------------------
@icon("12", "Claw", "gold", "An arcade claw on its cable, prongs open and ready to grab.")
def claw(p):
    s = []
    s.append(path("M128 0 V72", stroke=p["dk"], stroke_width="7"))
    s.append(path("M128 0 V72", stroke=p["b"], stroke_width="3", stroke_dasharray="3 2"))
    # centre prong (behind)
    cp = "M128 100 V158 Q128 176 116 188"
    s.append(path(cp, fill="none", stroke=p["dk"], stroke_width="16", stroke_linecap="round", stroke_linejoin="round"))
    s.append(path(cp, fill="none", stroke=p["c"], stroke_width="10", stroke_linecap="round"))
    for sgn in (-1, 1):
        pr = f"M{128+sgn*16} 100 L{128+sgn*52} 138 Q{128+sgn*60} 148 {128+sgn*56} 166 L{128+sgn*42} 194"
        s.append(path(pr, fill="none", stroke=p["dk"], stroke_width="19", stroke_linecap="round", stroke_linejoin="round"))
        s.append(path(pr, fill="none", stroke="url(#metal)", stroke_width="12", stroke_linecap="round", stroke_linejoin="round"))
        s.append(path(f"M{128+sgn*18} 97 L{128+sgn*50} 132", fill="none", stroke="#fff", stroke_opacity=".55", stroke_width="2", stroke_linecap="round"))
        s.append(path(f"M{128+sgn*42} 194 L{128+sgn*30} 190", fill="none", stroke=p["dk"], stroke_width="10", stroke_linecap="round"))
        s.append(path(f"M{128+sgn*42} 194 L{128+sgn*30} 190", fill="none", stroke=p["hi"], stroke_width="5", stroke_linecap="round"))
        s.append(f'<circle cx="{128+sgn*52}" cy="138" r="7" fill="{p["dk"]}"/><circle cx="{128+sgn*52}" cy="138" r="3.5" fill="{p["hi"]}"/>')
    # hub
    s.append(f'<rect x="100" y="70" width="56" height="36" rx="10" fill="{p["dk"]}"/>')
    s.append(f'<rect x="103" y="73" width="50" height="30" rx="8" fill="url(#metal)"/>')
    s.append(f'<rect x="103" y="84" width="50" height="6" fill="{p["dk"]}" opacity=".45"/>')
    s.append(f'<rect x="114" y="60" width="28" height="14" rx="4" fill="{p["dk"]}"/><rect x="117" y="62" width="22" height="10" rx="3" fill="{p["a"]}"/>')
    s.append(f'<circle cx="128" cy="96" r="3" fill="{p["a"]}"/>')
    s.append(f'<ellipse cx="128" cy="222" rx="40" ry="9" fill="url(#shadow)" opacity=".45"/>')
    return "\n".join(s)

# 13 ---------------------------------------------------------------------------------
@icon("13", "Crane Hook", "ember", "A pulley block lowering a forged hook with its safety latch.")
def hook(p):
    s = []
    for x in (110, 146):
        s.append(path(f"M{x} 0 V48", stroke=p["dk"], stroke_width="6"))
        s.append(path(f"M{x} 0 V48", stroke=p["b"], stroke_width="2.5", stroke_dasharray="3 2"))
    s.append(f'<rect x="88" y="40" width="80" height="62" rx="16" fill="{p["dk"]}"/>')
    s.append(f'<rect x="92" y="44" width="72" height="54" rx="13" fill="url(#g)"/>')
    s.append(f'<circle cx="128" cy="68" r="18" fill="{p["dk"]}"/><circle cx="128" cy="68" r="12" fill="none" stroke="{p["b"]}" stroke-width="3"/><circle cx="128" cy="68" r="4" fill="{p["hi"]}"/>')
    for x, y in ((100, 52), (156, 52), (100, 90), (156, 90)):
        s.append(f'<circle cx="{x}" cy="{y}" r="3" fill="{p["dk"]}"/>')
    s.append(path("M96 50 Q96 46 102 46 H154", fill="none", stroke="#fff", stroke_opacity=".5", stroke_width="2", stroke_linecap="round"))
    s.append(f'<rect x="118" y="100" width="20" height="18" rx="3" fill="{p["dk"]}"/><rect x="121" y="102" width="14" height="14" rx="2" fill="url(#metal)"/>')
    hk = "M128 118 V170 A30 30 0 1 1 68 170 L70 150"
    s.append(path(hk, fill="none", stroke=p["dk"], stroke_width="26", stroke_linecap="round", stroke_linejoin="round"))
    s.append(path(hk, fill="none", stroke="url(#metal)", stroke_width="19", stroke_linecap="round", stroke_linejoin="round"))
    s.append(path("M122 122 V170 A24 24 0 0 0 128 186", fill="none", stroke="#fff", stroke_opacity=".5", stroke_width="2.5", stroke_linecap="round"))
    s.append(path("M70 146 L62 158 L78 156Z", fill=p["dk"]))
    s.append(f'<ellipse cx="98" cy="226" rx="38" ry="8" fill="url(#shadow)" opacity=".45"/>')
    return "\n".join(s)

# 14 ---------------------------------------------------------------------------------
@icon("14", "Vault", "teal", "A round vault door: bolted rim, inner plate and spoked wheel.")
def vault(p):
    s = [f'<circle cx="132" cy="132" r="92" fill="#000" opacity=".45" filter="url(#blur)"/>']
    for y in (82, 174):
        s.append(f'<rect x="30" y="{y-14}" width="16" height="28" rx="4" fill="{p["dk"]}"/><rect x="32" y="{y-12}" width="12" height="24" rx="3" fill="url(#metal)"/>')
    s.append(f'<circle cx="128" cy="128" r="90" fill="{p["dk"]}"/>')
    s.append(f'<circle cx="128" cy="128" r="86" fill="url(#g)"/>')
    s.append(f'<circle cx="128" cy="128" r="86" fill="none" stroke="#fff" stroke-opacity=".3" stroke-width="1.5"/>')
    for i in range(12):
        a = 2 * math.pi * i / 12
        x, y = 128 + 75 * math.cos(a), 128 + 75 * math.sin(a)
        s.append(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="5.5" fill="{p["dk"]}"/><circle cx="{x-1.2:.1f}" cy="{y-1.2:.1f}" r="3.2" fill="{p["hi"]}" opacity=".75"/>')
    s.append(f'<circle cx="128" cy="128" r="64" fill="{p["dk"]}" stroke="#000" stroke-opacity=".4" stroke-width="3"/>')
    s.append(f'<circle cx="128" cy="128" r="64" fill="url(#glow)" opacity=".8"/>')
    for i in range(60):
        a = 2 * math.pi * i / 60
        r1 = 56 if i % 5 else 50
        s.append(f'<line x1="{128+r1*math.cos(a):.1f}" y1="{128+r1*math.sin(a):.1f}" x2="{128+60*math.cos(a):.1f}" y2="{128+60*math.sin(a):.1f}" stroke="{p["b"]}" stroke-width="{2 if i%5==0 else 1}" opacity=".6"/>')
    for i in range(6):
        a = 2 * math.pi * i / 6 - math.pi / 2
        x, y = 128 + 40 * math.cos(a), 128 + 40 * math.sin(a)
        s.append(f'<line x1="128" y1="128" x2="{x:.1f}" y2="{y:.1f}" stroke="{p["dk"]}" stroke-width="10" stroke-linecap="round"/>')
        s.append(f'<line x1="128" y1="128" x2="{x:.1f}" y2="{y:.1f}" stroke="url(#metal)" stroke-width="5.5" stroke-linecap="round"/>')
        s.append(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="7" fill="{p["dk"]}"/><circle cx="{x:.1f}" cy="{y:.1f}" r="5" fill="{p["b"]}"/>')
    s.append(f'<circle cx="128" cy="128" r="15" fill="{p["dk"]}"/><circle cx="128" cy="128" r="11" fill="url(#metal)"/><circle cx="128" cy="128" r="3.5" fill="{p["dk"]}"/>')
    return "\n".join(s)

# 15 ---------------------------------------------------------------------------------
@icon("15", "Loot Chest", "gold", "A banded chest with a keyhole lock, light leaking from the lid.")
def chest(p):
    defs = f'''<linearGradient id="wood" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{p['c']}"/><stop offset="1" stop-color="{p['dk']}"/></linearGradient>'''
    s = [shadow(rx=84, cy=206)]
    s.append(f'<ellipse cx="128" cy="124" rx="70" ry="12" fill="{p["b"]}" opacity=".7" filter="url(#blur)"/>')
    lid = "M58 124 V104 Q58 66 128 66 Q198 66 198 104 V124Z"
    s.append(path(lid, fill="url(#wood)", stroke=p["dk"], stroke_width="4", stroke_linejoin="round"))
    s.append(path("M60 104 Q60 70 128 70 Q196 70 196 104", fill="none", stroke="#fff", stroke_opacity=".3", stroke_width="2"))
    s.append(path("M58 100 H198 M62 86 Q128 76 194 86", fill="none", stroke=p["dk"], stroke_opacity=".55", stroke_width="2"))
    s.append(f'<rect x="58" y="128" width="140" height="72" rx="6" fill="url(#wood)" stroke="{p["dk"]}" stroke-width="4"/>')
    for y in (150, 174):
        s.append(f'<line x1="60" y1="{y}" x2="196" y2="{y}" stroke="{p["dk"]}" stroke-opacity=".55" stroke-width="2"/>')
    s.append(f'<rect x="56" y="122" width="144" height="8" rx="2" fill="{p["hi"]}"/>')
    s.append(f'<rect x="56" y="122" width="144" height="8" rx="2" fill="{p["b"]}" opacity=".5" filter="url(#blur)"/>')
    for x in (78, 166):
        s.append(path(f"M{x} 124 V{82 if x<128 else 82} Q{x} {74} {x+6} {72} H{x+6} V124Z", fill=p["dk"]))
        s.append(f'<rect x="{x}" y="72" width="12" height="52" rx="2" fill="url(#metal)" stroke="{p["dk"]}" stroke-width="2"/>')
        s.append(f'<rect x="{x}" y="130" width="12" height="70" rx="2" fill="url(#metal)" stroke="{p["dk"]}" stroke-width="2"/>')
        for y in (84, 112, 142, 166, 190):
            s.append(f'<circle cx="{x+6}" cy="{y}" r="2" fill="{p["dk"]}"/>')
    s.append(f'<rect x="112" y="112" width="32" height="38" rx="6" fill="{p["dk"]}"/><rect x="115" y="115" width="26" height="32" rx="4" fill="url(#metal)"/>')
    s.append(path("M128 124 a5 5 0 1 1 0.01 0Z M126 128 L124 140 H132 L130 128Z", fill=p["dk"]))
    s += [sparkle(204, 92, 6, p["hi"], ".85"), sparkle(52, 98, 4, p["b"], ".7")]
    return defs, "\n".join(s)

# 16 ---------------------------------------------------------------------------------
@icon("16", "Drawer", "sky", "A filing cabinet with one drawer pulled out, folders showing.")
def drawer(p):
    s = [shadow(rx=72, cy=214)]
    s.append(f'<rect x="64" y="44" width="128" height="164" rx="12" fill="{p["dk"]}"/>')
    s.append(f'<rect x="68" y="48" width="120" height="156" rx="9" fill="url(#gv)"/>')
    s.append(f'<rect x="68" y="48" width="120" height="156" rx="9" fill="#000" fill-opacity=".25"/>')
    s.append(path("M72 52 H184", stroke="#fff", stroke_opacity=".45", stroke_width="1.6"))
    # closed drawers
    for y in (58, 160):
        s.append(f'<rect x="78" y="{y}" width="100" height="36" rx="5" fill="{p["a"]}" stroke="{p["dk"]}" stroke-width="3"/>')
        s.append(f'<rect x="112" y="{y+8}" width="32" height="10" rx="2" fill="{p["hi"]}" fill-opacity=".85" stroke="{p["dk"]}" stroke-width="1.5"/>')
        s.append(f'<rect x="114" y="{y+23}" width="28" height="6" rx="3" fill="{p["dk"]}"/>')
    # open slot
    s.append(f'<rect x="78" y="102" width="100" height="50" rx="4" fill="{p["t2"]}"/>')
    # folders peeking out
    cols = [p["b"], p["hi"], p["a"], p["b"], p["hi"]]
    for i, x in enumerate((78, 96, 116, 134, 152)):
        s.append(f'<rect x="{x+4}" y="{98 - (i%2)*4}" width="22" height="30" rx="3" fill="{cols[i]}" stroke="{p["dk"]}" stroke-width="2"/>')
    s.append(path("M82 118 L64 128 H192 L174 118Z", fill=p["c"], stroke=p["dk"], stroke_width="2.5", stroke_linejoin="round"))
    s.append(f'<rect x="60" y="126" width="136" height="44" rx="6" fill="url(#gv)" stroke="{p["dk"]}" stroke-width="3.5"/>')
    s.append(path("M66 130 H190", stroke="#fff", stroke_opacity=".55", stroke_width="1.6"))
    s.append(f'<rect x="110" y="134" width="36" height="12" rx="2" fill="{p["hi"]}" stroke="{p["dk"]}" stroke-width="1.5"/>')
    s.append(path("M114 140 H138", stroke=p["dk"], stroke_width="2", stroke_linecap="round", opacity=".6"))
    s.append(f'<rect x="110" y="152" width="36" height="8" rx="4" fill="{p["dk"]}"/>')
    return "\n".join(s)

# 17 ---------------------------------------------------------------------------------
@icon("17", "Shelf", "mint", "A two-tier rack of neatly stowed cartons: a local store of packages.")
def shelf(p):
    s = [shadow(rx=86, cy=216, op=".4")]
    def carton(x, y, w, h, col):
        o = [f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="3" fill="{col}" stroke="{p["dk"]}" stroke-width="3"/>',
             f'<rect x="{x}" y="{y}" width="{w}" height="{h*.22:.1f}" rx="3" fill="#fff" fill-opacity=".18"/>',
             f'<rect x="{x+w/2-5:.1f}" y="{y}" width="10" height="{h*.45:.1f}" fill="{p["hi"]}" fill-opacity=".55"/>',
             f'<rect x="{x+6}" y="{y+h-16}" width="{min(22, w-12)}" height="9" rx="1.5" fill="{p["dk"]}" fill-opacity=".45"/>']
        return "".join(o)
    s.append(carton(72, 74, 48, 44, p["a"])); s.append(carton(126, 90, 32, 28, p["b"])); s.append(carton(162, 98, 24, 20, p["c"]))
    s.append(carton(70, 148, 60, 46, p["c"])); s.append(carton(136, 160, 46, 34, p["a"]))
    for y in (118, 194):
        s.append(f'<rect x="54" y="{y}" width="148" height="10" rx="2" fill="url(#gh)" stroke="{p["dk"]}" stroke-width="3"/>')
        s.append(f'<rect x="56" y="{y+10}" width="144" height="4" fill="#000" opacity=".35"/>')
    for x in (50, 196):
        s.append(f'<rect x="{x}" y="46" width="10" height="168" rx="3" fill="{p["dk"]}"/><rect x="{x+2}" y="48" width="6" height="164" rx="2" fill="url(#metal)"/>')
        for y in range(60, 210, 14):
            s.append(f'<circle cx="{x+5}" cy="{y}" r="1.4" fill="{p["dk"]}"/>')
    s.append(f'<rect x="50" y="44" width="156" height="8" rx="3" fill="{p["dk"]}"/><rect x="52" y="45" width="152" height="5" rx="2" fill="url(#metal)"/>')
    return "\n".join(s)

# 18 ---------------------------------------------------------------------------------
@icon("18", "Puzzle Piece", "magenta", "A single thick jigsaw piece: one module that fits.")
def puzzle(p):
    d = ("M76 76 H112 A18 18 0 1 1 144 76 H180 V112 A18 18 0 1 1 180 144 V180 H144 "
         "A18 18 0 1 0 112 180 H76 V144 A18 18 0 1 0 76 112Z")
    s = [f'<ellipse cx="134" cy="214" rx="70" ry="12" fill="url(#shadow)" opacity=".5"/>']
    s.append(f'<g transform="rotate(-10 128 128)">')
    for i in range(10, 0, -1):
        s.append(f'<path d="{d}" transform="translate({i*.6:.1f} {i*.9:.1f})" fill="{p["dk"] if i>1 else p["c"]}"/>')
    s.append(path(d, fill=p["c"], transform="translate(5 8)"))
    s.append(path(d, fill="#000", fill_opacity=".3", transform="translate(5 8)"))
    s.append(path(d, fill="url(#g)", stroke=p["dk"], stroke_width="3", stroke_linejoin="round"))
    s.append(path("M80 79 H110 M80 79 V110", stroke="#fff", stroke_opacity=".5", stroke_width="2", stroke_linecap="round", fill="none"))
    s.append(f'<circle cx="128" cy="128" r="14" fill="{p["dk"]}" fill-opacity=".35"/><circle cx="128" cy="128" r="6" fill="{p["hi"]}" opacity=".8"/>')
    s.append("</g>")
    return "\n".join(s)

# 19 ---------------------------------------------------------------------------------
@icon("19", "Shipping Tag", "teal", "A luggage tag on a string, barcode and all.")
def tag(p):
    s = [f'<ellipse cx="140" cy="214" rx="64" ry="10" fill="url(#shadow)" opacity=".45"/>']
    s.append(path("M86 124 C60 104 40 80 30 20", fill="none", stroke=p["dk"], stroke_width="7", stroke_linecap="round"))
    s.append(path("M86 124 C60 104 40 80 30 20", fill="none", stroke=p["b"], stroke_width="3", stroke_linecap="round", stroke_dasharray="4 2"))
    s.append('<g transform="rotate(-18 130 132)">')
    t = "M98 86 H206 Q214 86 214 94 V170 Q214 178 206 178 H98 L66 148 V116Z"
    s.append(path(t, fill=p["dk"], transform="translate(4 6)", opacity=".8"))
    s.append(path(t, fill="url(#gv)", stroke=p["dk"], stroke_width="4", stroke_linejoin="round"))
    s.append(path("M100 92 H204", stroke="#fff", stroke_opacity=".5", stroke_width="2"))
    s.append(f'<circle cx="88" cy="132" r="12" fill="{p["dk"]}"/><circle cx="88" cy="132" r="9" fill="none" stroke="url(#metal)" stroke-width="4"/><circle cx="88" cy="132" r="5" fill="{p["t2"]}"/>')
    s.append(f'<rect x="112" y="100" width="88" height="22" rx="3" fill="{p["hi"]}" fill-opacity=".9"/>')
    x = 116
    for i, w in enumerate([2, 1, 3, 1, 2, 2, 1, 3, 1, 1, 2, 3, 1, 2, 1, 3, 2, 1, 2, 1, 3, 1]):
        if i % 2 == 0:
            s.append(f'<rect x="{x}" y="103" width="{w*1.4:.1f}" height="16" fill="{p["dk"]}"/>')
        x += w * 1.4 + 1.6
    for y, w in ((134, 72), (146, 54), (158, 64)):
        s.append(f'<rect x="114" y="{y}" width="{w}" height="6" rx="3" fill="{p["dk"]}" opacity=".55"/>')
    s.append("</g>")
    return "\n".join(s)

# 20 ---------------------------------------------------------------------------------
@icon("20", "Y Cube", "iris", "A dark cube whose three front edges glow as a Y: the box and the name in one shape.")
def ycube(p):
    cx, cy, r = 128, 132, 84
    h = [(cx + r * math.cos(math.radians(-90 + 60 * i)), cy + r * math.sin(math.radians(-90 + 60 * i))) for i in range(6)]
    top, ur, lr, bot, ll, ul = h; C = (cx, cy)
    defs = f'''<linearGradient id="fTop" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{p['a']}" stop-opacity=".45"/><stop offset="1" stop-color="{p['dk']}"/></linearGradient>
    <linearGradient id="fL" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{p['dk']}"/><stop offset="1" stop-color="#0a0a1c"/></linearGradient>
    <linearGradient id="fR" x1="1" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{p['c']}" stop-opacity=".55"/><stop offset="1" stop-color="{p['dk']}"/></linearGradient>'''
    s = [shadow(rx=80, cy=222)]
    s.append(poly([top, ur, C, ul], fill="url(#fTop)"))
    s.append(poly([ul, C, bot, ll], fill="url(#fL)"))
    s.append(poly([C, ur, lr, bot], fill="url(#fR)"))
    s.append(poly(h, fill="none", stroke=p["b"], stroke_opacity=".55", stroke_width="2.5", stroke_linejoin="round"))
    s.append(path(f"M{P(lerp(ul,top,.1))} L{P(top)} L{P(lerp(top,ur,.9))}", fill="none", stroke="#fff", stroke_opacity=".45", stroke_width="1.6"))
    y = f"M{P(lerp(C, ul, .86))} L{P(C)} L{P(lerp(C, ur, .86))} M{P(C)} L{P(lerp(C, bot, .86))}"
    s.append(path(y, fill="none", stroke=p["a"], stroke_width="26", stroke_linecap="round", stroke_linejoin="round", opacity=".55", filter="url(#blur)"))
    s.append(path(y, fill="none", stroke=p["dk"], stroke_width="20", stroke_linecap="round", stroke_linejoin="round"))
    s.append(path(y, fill="none", stroke="url(#g)", stroke_width="14", stroke_linecap="round", stroke_linejoin="round"))
    s.append(path(y, fill="none", stroke="#fff", stroke_width="3", stroke_linecap="round", stroke_linejoin="round", opacity=".6"))
    s += [sparkle(196, 56, 6, p["hi"], ".8")]
    return defs, "\n".join(s)


index = []
for id_, title, pal, blurb, fn in ICONS:
    p = PAL[pal]
    res = fn(p)
    defs, body = res if isinstance(res, tuple) else ("", res)
    slug = title.lower().replace(" ", "-")
    fname = f"{id_}-{slug}.svg"
    with open(os.path.join(OUT, fname), "w") as f:
        f.write(frame(p, body, defs))
    index.append(dict(id=id_, title=title, palette=pal, blurb=blurb, file=fname))
with open(os.path.join(OUT, "index.json"), "w") as f:
    json.dump(index, f, indent=1)
print(len(index), "icons")
