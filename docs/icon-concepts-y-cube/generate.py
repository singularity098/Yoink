#!/usr/bin/env python3
"""Ten variations on the Y wire cube: a wireframe cube whose three front edges glow as a Y."""
import json, math, os, sys

src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "icon-concepts-v2", "generate.py")).read()
exec(src.split("ICONS = []")[0].replace("OUT = sys.argv[1]\nos.makedirs(OUT, exist_ok=True)", ""))

OUT = sys.argv[1]
os.makedirs(OUT, exist_ok=True)

def geo(h=78, w=64, top=56):
    k = box(128, top, w, w, h)
    k["C"] = lerp(k["T"], k["Fb"], .5)
    return k

def Y(k, t=1.0):
    F = k["F"]
    return f"M{P(lerp(F, k['L'], t))} L{P(F)} L{P(lerp(F, k['R'], t))} M{P(F)} L{P(lerp(F, k['Fb'], t))}"

def REST(k):
    return f"M{P(k['L'])} L{P(k['T'])} L{P(k['R'])} M{P(k['L'])} L{P(k['Lb'])} L{P(k['Fb'])} L{P(k['Rb'])} L{P(k['R'])}"

def HIDDEN(k):
    return f"M{P(k['T'])} L{P(k['Tb'])} M{P(k['Lb'])} L{P(k['Tb'])} L{P(k['Rb'])}"

def stroke(d, color, w, **kw):
    kw.setdefault("stroke_linecap", "round"); kw.setdefault("stroke_linejoin", "round")
    return path(d, fill="none", stroke=color, stroke_width=w, **kw)

def glow_y(d, p, w):
    return "".join([stroke(d, p["a"], w * 2, opacity=".55", filter="url(#blur)"),
                    stroke(d, p["dk"], w + 6),
                    stroke(d, "url(#g)", w),
                    stroke(d, "#fff", max(1.5, w * .22), opacity=".6")])

def node(v, r, p, fill=None, halo=True):
    s = f'<circle cx="{v[0]:.1f}" cy="{v[1]:.1f}" r="{r*1.7:.1f}" fill="{p["a"]}" opacity=".3"/>' if halo else ""
    return s + f'<circle cx="{v[0]:.1f}" cy="{v[1]:.1f}" r="{r}" fill="{fill or p["hi"]}" stroke="{p["dk"]}" stroke-width="2"/>'

CORE = lambda p: f'''<radialGradient id="core" cx=".5" cy=".5" r=".5"><stop offset="0" stop-color="#fff"/><stop offset=".35" stop-color="{p['b']}"/><stop offset="1" stop-color="{p['a']}" stop-opacity="0"/></radialGradient>'''

V = []
def var(id_, title, pal, blurb):
    def d(fn):
        V.append((id_, title, pal, blurb, fn)); return fn
    return d

@var("01", "Bright Y", "iris", "The wire cube as it was, but the three front edges are thick and lit: the Y leads, the rest frames it.")
def v1(p):
    k = geo(); s = [shadow(rx=74, op=".35")]
    s.append(stroke(HIDDEN(k), p["b"], 2, stroke_dasharray="4 5", opacity=".35"))
    s.append(stroke(REST(k), p["a"], 4, opacity=".75"))
    s.append(stroke(REST(k), "#fff", 1, opacity=".35"))
    s.append(glow_y(Y(k), p, 11))
    for n in ("T", "R", "L", "Lb", "Fb", "Rb"):
        s.append(node(k[n], 5, p, halo=False))
    s.append(node(k["F"], 9, p))
    return "\n".join(s)

@var("02", "Ghost Cube", "magenta", "Only the Y is solid; the rest of the cube is a faint dashed outline.")
def v2(p):
    k = geo(); s = [shadow(rx=70, op=".3")]
    for f in ([k["T"], k["R"], k["F"], k["L"]], [k["L"], k["F"], k["Fb"], k["Lb"]], [k["F"], k["R"], k["Rb"], k["Fb"]]):
        s.append(poly(f, fill=p["a"], fill_opacity=".07"))
    s.append(stroke(HIDDEN(k), p["b"], 2, stroke_dasharray="2 6", opacity=".3"))
    s.append(stroke(REST(k), p["b"], 2.5, stroke_dasharray="6 6", opacity=".55"))
    s.append(glow_y(Y(k), p, 14))
    for n in ("T", "R", "L", "Lb", "Fb", "Rb"):
        s.append(f'<circle cx="{k[n][0]:.1f}" cy="{k[n][1]:.1f}" r="3" fill="{p["b"]}" opacity=".7"/>')
    return CORE(p), "\n".join(s + [f'<circle cx="{k["F"][0]}" cy="{k["F"][1]}" r="16" fill="url(#core)"/>'])

@var("03", "Hex Star", "sky", "Seen straight on, front and back corners meet: the lit Y and the faint upside-down back Y make a star in a hexagon.")
def v3(p):
    k = geo(h=72, w=72, top=56); s = [shadow(rx=78, op=".3")]
    hexd = f"M{P(k['T'])} L{P(k['R'])} L{P(k['Rb'])} L{P(k['Fb'])} L{P(k['Lb'])} L{P(k['L'])}Z"
    s.append(path(hexd, fill=p["dk"], fill_opacity=".5"))
    s.append(stroke(f"M{P(k['F'])} L{P(k['T'])} M{P(k['F'])} L{P(k['Lb'])} M{P(k['F'])} L{P(k['Rb'])}", p["b"], 3, opacity=".35"))
    s.append(stroke(hexd, p["a"], 5, opacity=".85"))
    s.append(stroke(hexd, "#fff", 1.2, opacity=".4"))
    s.append(glow_y(Y(k), p, 12))
    for n in ("T", "R", "L", "Lb", "Fb", "Rb"):
        s.append(node(k[n], 5.5, p, halo=False))
    s.append(node(k["F"], 9, p))
    return "\n".join(s)

@var("04", "Neon Tube", "crimson", "Every edge is a hollow glass tube; the Y is the one switched on.")
def v4(p):
    k = geo(); s = [shadow(rx=74, op=".35")]
    s.append(stroke(HIDDEN(k), p["c"], 2, opacity=".3"))
    s.append(stroke(REST(k), p["c"], 8, opacity=".5"))
    s.append(stroke(REST(k), p["t2"], 4))
    s.append(stroke(Y(k), p["a"], 26, opacity=".7", filter="url(#blur)"))
    s.append(stroke(Y(k), p["a"], 12))
    s.append(stroke(Y(k), p["hi"], 5))
    for n in ("T", "R", "L", "Lb", "Fb", "Rb"):
        v = k[n]; s.append(f'<circle cx="{v[0]:.1f}" cy="{v[1]:.1f}" r="6" fill="{p["t2"]}" stroke="{p["c"]}" stroke-width="2.5"/>')
    v = k["F"]; s.append(f'<circle cx="{v[0]}" cy="{v[1]}" r="9" fill="{p["hi"]}" stroke="{p["a"]}" stroke-width="3"/>')
    return "\n".join(s)

@var("05", "Circuit", "mint", "The edges are board traces and the corners are solder pads; the Y carries the signal.")
def v5(p):
    k = geo(); s = []
    for f, op in (([k["T"], k["R"], k["F"], k["L"]], ".16"), ([k["L"], k["F"], k["Fb"], k["Lb"]], ".1"), ([k["F"], k["R"], k["Rb"], k["Fb"]], ".06")):
        s.append(poly(f, fill=p["a"], fill_opacity=op))
    # little side traces on the faces
    for a, b in ((lerp(k["L"], k["F"], .5), lerp(k["Lb"], k["Fb"], .5)), (lerp(k["F"], k["R"], .5), lerp(k["Fb"], k["Rb"], .5))):
        m = lerp(a, b, .25); n_ = lerp(a, b, .7)
        s.append(stroke(f"M{P(m)} L{P(n_)}", p["c"], 2.5, opacity=".7"))
        s.append(f'<circle cx="{n_[0]:.1f}" cy="{n_[1]:.1f}" r="3" fill="none" stroke="{p["c"]}" stroke-width="2" opacity=".8"/>')
    s.append(stroke(REST(k), p["c"], 4))
    s.append(stroke(Y(k), p["dk"], 14))
    s.append(stroke(Y(k), p["b"], 8))
    s.append(stroke(Y(k), p["hi"], 2.5, stroke_dasharray="1 7", opacity=".9"))
    for n in ("T", "R", "L", "Lb", "Fb", "Rb"):
        v = k[n]; s.append(f'<circle cx="{v[0]:.1f}" cy="{v[1]:.1f}" r="7" fill="{p["dk"]}" stroke="{p["c"]}" stroke-width="3"/><circle cx="{v[0]:.1f}" cy="{v[1]:.1f}" r="2.4" fill="{p["c"]}"/>')
    v = k["F"]; s.append(f'<circle cx="{v[0]}" cy="{v[1]}" r="11" fill="{p["dk"]}" stroke="{p["hi"]}" stroke-width="3.5"/><circle cx="{v[0]}" cy="{v[1]}" r="4" fill="{p["hi"]}"/>')
    return "\n".join(s)

@var("06", "Glass Block", "teal", "Frosted glass faces with a bright Y running along the front edges.")
def v6(p):
    k = geo(); s = [shadow(rx=76, op=".45")]
    defs = f'''<linearGradient id="glassT" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{p['hi']}" stop-opacity=".45"/><stop offset="1" stop-color="{p['a']}" stop-opacity=".15"/></linearGradient>
    <linearGradient id="glassL" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{p['a']}" stop-opacity=".28"/><stop offset="1" stop-color="{p['c']}" stop-opacity=".08"/></linearGradient>
    <linearGradient id="glassR" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{p['b']}" stop-opacity=".22"/><stop offset="1" stop-color="{p['a']}" stop-opacity=".05"/></linearGradient>'''
    s.append(stroke(HIDDEN(k), p["b"], 2, opacity=".3"))
    s.append(poly([k["L"], k["F"], k["Fb"], k["Lb"]], fill="url(#glassL)"))
    s.append(poly([k["F"], k["R"], k["Rb"], k["Fb"]], fill="url(#glassR)"))
    s.append(poly([k["T"], k["R"], k["F"], k["L"]], fill="url(#glassT)"))
    s.append(poly([lerp(k["T"], k["F"], .12), lerp(k["T"], k["R"], .55), lerp(k["L"], k["F"], .3)], fill="#fff", fill_opacity=".12"))
    s.append(stroke(REST(k), p["b"], 3, opacity=".8"))
    s.append(glow_y(Y(k), p, 9))
    for n in ("T", "R", "L", "Lb", "Fb", "Rb"):
        s.append(f'<circle cx="{k[n][0]:.1f}" cy="{k[n][1]:.1f}" r="3.5" fill="{p["hi"]}"/>')
    s.append(node(k["F"], 7.5, p))
    return defs, "\n".join(s)

@var("07", "Split Faces", "iris", "Three solid faces pulled slightly apart; light shows through the gaps as a Y.")
def v7(p):
    k = geo(h=72, w=72, top=54)
    T, R, F, L, Lb, Fb, Rb = (k[n] for n in ("T", "R", "F", "L", "Lb", "Fb", "Rb"))
    defs = f'''<linearGradient id="sT" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{p['a']}" stop-opacity=".55"/><stop offset="1" stop-color="{p['dk']}"/></linearGradient>
    <linearGradient id="sL" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{p['dk']}"/><stop offset="1" stop-color="{p['t2']}"/></linearGradient>
    <linearGradient id="sR" x1="1" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{p['c']}" stop-opacity=".6"/><stop offset="1" stop-color="{p['dk']}"/></linearGradient>'''
    s = [shadow(rx=80, cy=220)]
    s.append(stroke(Y(k), p["a"], 30, opacity=".7", filter="url(#blur)"))
    s.append(stroke(Y(k), "url(#g)", 12))
    s.append(stroke(Y(k), "#fff", 4, opacity=".8"))
    def shrink(face, d=12):
        c = (sum(x for x, _ in face) / 4, sum(y for _, y in face) / 4)
        return [lerp(v, c, d / math.dist(v, c)) for v in face]
    for face, fill in (([T, R, F, L], "url(#sT)"), ([L, F, Fb, Lb], "url(#sL)"), ([F, R, Rb, Fb], "url(#sR)")):
        f = shrink(face)
        s.append(poly(f, fill=fill, stroke=p["b"], stroke_opacity=".55", stroke_width="2", stroke_linejoin="round"))
    s.append(path(f"M{P(lerp(L,T,.12))} L{P(lerp(T,F,.06))} L{P(lerp(T,R,.88))}", fill="none", stroke="#fff", stroke_opacity=".35", stroke_width="1.5"))
    return defs, "\n".join(s)

@var("08", "Constellation", "sky", "Stars at the corners joined by faint lines; the Y is the bright asterism.")
def v8(p):
    k = geo(); s = []
    s.append(stroke(HIDDEN(k), p["b"], 1.2, stroke_dasharray="2 4", opacity=".35"))
    s.append(stroke(REST(k), p["b"], 1.6, opacity=".5"))
    s.append(stroke(Y(k), p["a"], 14, opacity=".5", filter="url(#blur)"))
    s.append(stroke(Y(k), p["hi"], 4))
    for n, r in (("T", 5), ("R", 6), ("L", 6), ("Lb", 5), ("Fb", 7), ("Rb", 5), ("Tb", 3)):
        s.append(sparkle(round(k[n][0], 1), round(k[n][1], 1), r * 1.9, p["hi"], ".95" if n != "Tb" else ".5"))
    s.append(sparkle(k["F"][0], k["F"][1], 18, "#fff"))
    s.append(f'<circle cx="{k["F"][0]}" cy="{k["F"][1]}" r="20" fill="url(#core)"/>')
    for x, y, r in ((44, 52, 2), (210, 60, 1.5), (204, 200, 2), (50, 196, 1.5), (180, 34, 1.2), (36, 130, 1.2), (222, 132, 1.5)):
        s.append(f'<circle cx="{x}" cy="{y}" r="{r}" fill="{p["b"]}" opacity=".6"/>')
    return CORE(p), "\n".join(s)

@var("09", "Core Beams", "magenta", "A glowing core at the front corner fires the Y out as three beams that fade into a thin cage.")
def v9(p):
    k = geo(); s = [shadow(rx=72, op=".35")]
    F = k["F"]
    defs = CORE(p)
    for n in ("L", "R", "Fb"):
        v = k[n]
        defs += f'''<linearGradient id="beam{n}" gradientUnits="userSpaceOnUse" x1="{F[0]}" y1="{F[1]}" x2="{v[0]:.1f}" y2="{v[1]:.1f}"><stop offset="0" stop-color="#fff"/><stop offset=".45" stop-color="{p['b']}"/><stop offset="1" stop-color="{p['a']}" stop-opacity=".25"/></linearGradient>'''
    s.append(stroke(HIDDEN(k), p["b"], 1.5, stroke_dasharray="3 5", opacity=".3"))
    s.append(stroke(REST(k), p["c"], 2.5, opacity=".8"))
    for n in ("L", "R", "Fb"):
        d = f"M{P(F)} L{P(k[n])}"
        s.append(stroke(d, p["a"], 22, opacity=".45", filter="url(#blur)"))
        s.append(stroke(d, f"url(#beam{n})", 10))
    for n in ("T", "R", "L", "Lb", "Fb", "Rb"):
        s.append(f'<circle cx="{k[n][0]:.1f}" cy="{k[n][1]:.1f}" r="4" fill="{p["dk"]}" stroke="{p["b"]}" stroke-width="2"/>')
    s.append(f'<circle cx="{F[0]}" cy="{F[1]}" r="30" fill="url(#core)"/>')
    s.append(f'<circle cx="{F[0]}" cy="{F[1]}" r="8" fill="#fff"/>')
    return defs, "\n".join(s)

@var("10", "Flat Monoline", "iris", "Flat and bold, every line the same weight: the Y in the accent colour, the rest of the cube in a muted tone. Best at small sizes.")
def v10(p):
    k = geo(h=80, w=66, top=50); s = []
    s.append(stroke(REST(k), p["c"], 12, opacity=".55"))
    s.append(stroke(Y(k), p["hi"], 12))
    for n in ("T", "R", "L", "Lb", "Fb", "Rb"):
        s.append(f'<circle cx="{k[n][0]:.1f}" cy="{k[n][1]:.1f}" r="9" fill="{p["c"]}"/>')
    s.append(f'<circle cx="{k["F"][0]}" cy="{k["F"][1]}" r="13" fill="{p["hi"]}"/>')
    return "\n".join(s)

index = []
for id_, title, pal, blurb, fn in V:
    p = PAL[pal]
    res = fn(p)
    defs, body = res if isinstance(res, tuple) else ("", res)
    fname = f"{id_}-{title.lower().replace(' ', '-')}.svg"
    open(os.path.join(OUT, fname), "w").write(frame(p, body, defs))
    index.append(dict(id=id_, title=title, palette=pal, blurb=blurb, file=fname))
json.dump(index, open(os.path.join(OUT, "index.json"), "w"), indent=1)
print(len(index), "variations")
