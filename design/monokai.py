"""Ink landscape for the Monokai edition of Colibrium Flight."""
from math import pi, sin, cos
from random import Random

import cairo


def ink(ctx, code, opacity=1):
    ctx.set_source_rgba(*(int(code[i:i+2], 16)/255 for i in (0, 2, 4)), opacity)


def stroke(ctx, code, width=1, opacity=1):
    ink(ctx, code, opacity)
    ctx.set_line_width(width)
    ctx.stroke()


def dot(ctx, x, y, radius):
    ctx.new_sub_path()
    ctx.arc(x, y, radius, 0, 2*pi)


def sky(ctx, t, k, motion):
    ink(ctx, '21221e')
    ctx.paint()
    if not k:
        return
    haze = cairo.LinearGradient(0, 100, 0, 850)
    haze.add_color_stop_rgba(0, .21, .16, .28, 0)
    haze.add_color_stop_rgba(.8, .34, .24, .46, .50*k)
    haze.add_color_stop_rgba(1, .65, .43, .83, .64*k)
    ctx.set_source(haze)
    ctx.paint()
    rng = Random(99)
    for i in range(118):
        x = (rng.uniform(0, 2060)-motion*.061) % 2060 - 70
        y = rng.uniform(30, 670)
        r = rng.uniform(.65, 2.55)
        alpha = k * (.64+.32*sin(t*3.2+i))
        dot(ctx, x, y, r)
        ink(ctx, 'f6e7a2', alpha)
        ctx.fill()
        if i % 13 == 0:
            for dx, dy in [(0, 6), (3, 0)]:
                ctx.move_to(x-dx, y-dy)
                ctx.line_to(x+dx, y+dy)
            stroke(ctx, 'fef5b1', 1.3, alpha)


def mountain(ctx, x, horizon, size, seed):
    # A single carved profile. The snow channels follow the slope on
    # either side, with the broadest highlights just below the summit.
    rng = Random(seed)
    ctx.save()
    ctx.translate(x, horizon)
    ctx.scale(1.38*size, size)
    for side in [-1, 1]:
        ctx.save()
        ctx.scale(side, 1)
        shoulder = 41 if side == -1 else 29

        def profile(u):
            return (shoulder + 537*u - 92*u*u + 52*u**3,
                    -367 + 8*sin(9*u) + 386*(1-(1-u)**1.7))
        ctx.move_to(-1, 0)
        ridge = [(-1,-367), (13,-370), (22,-365)]
        for a,b in ridge:
            ctx.line_to(a,b)
        for i in range(181):
            u = i/180
            a, b = profile(u)
            ridge.append((a+17*u, b + rng.uniform(-3, 3) + 4*sin(42*u)))
            ctx.line_to(*ridge[-1])
        ctx.line_to(650, 0)
        ctx.close_path()
        ink(ctx, '262433' if side == -1 else '2c273a')
        ctx.fill()
        for i, (a, b) in enumerate(ridge[:-3]):
            u = i/180
            dx = rng.uniform(25, 105)*(1-u)
            dy = dx*(.82+1.6*(1-u)**5)*rng.uniform(.84, 1.25)
            ctx.move_to(a, b)
            ctx.curve_to(a+dx*.22, b+dy*.3, a+dx*.32, b+dy*.62, a+dx, b+dy)
            stroke(ctx, 'b18ae5', rng.uniform(.45, 2.5), rng.uniform(.06, .27))
        ctx.move_to(*ridge[0])
        for a, b in ridge[1:]:
            ctx.line_to(a, b)
        for i in reversed(range(len(ridge))):
            a, b = ridge[i]
            u = i/184
            d = (1-u)**8 * (34+54*rng.random() + 15*sin(43*u)) + 2.8
            ctx.line_to(a+d*(u+.15), b+d)
        ink(ctx, 'ae81ff' if side == -1 else 'c59bff')
        ctx.fill()
        ctx.restore()
    ctx.restore()


def shore(ctx, motion, y, layer):
    offset = motion * (.52 + layer*.32)
    def line(x):
        w = x + 673*layer
        return y - (79+41*sin(w*.007)+23*sin(w*.014)+10*sin(w*.043)
                    + 4*sin(w*.137)+3*sin(w*.271))*(1-layer*.34)
    ctx.save()
    ctx.translate(-offset, 0)
    left = int(offset//6)*6-18
    ctx.move_to(left, y+6)
    for x in range(left, left+1960, 6):
        ctx.line_to(x, line(x))
    ctx.line_to(left+1960, y+6)
    ink(ctx, ('55446d', '30283e', '191b1e')[layer])
    ctx.fill_preserve()
    stroke(ctx, ('b189e5','795994','716476')[layer], 2)
    if layer:
        for x in range(left, left+1960, 6):
            h = (1.5+sin(238.1*x)+.45*cos(.05*x))*(7+layer*5)
            base = line(x)+4
            ctx.move_to(x, base-h)
            for sign in (1, -1):
                for a in range(1, 5):
                    ctx.line_to(x+sign*(.04*h*a+1), base-h+h*a/4)
                    ctx.line_to(x+sign*.014*h*a, base-h+h*a/4.6)
                ctx.line_to(x, base+1)
                ctx.close_path()
                ctx.move_to(x, base-h)
        ink(ctx, ('', '30283e','191b1e')[layer])
        ctx.fill()
    ctx.restore()


def reflection(ctx, t, x, y, width, scale, hue):
    # Broken bands contract and stretch as ripples cross the light.
    for i in range(90):
        d = i/89
        w = width*(1-.64*d)*(.52+.24*sin(i*91+t*6)+.23*cos(i*49-t*4))
        xx = x + width*(.18*sin(i*3+t*3)+.08*cos(i*19+t*8))
        yy = y + scale*(d**1.45*265+2*d*sin(i*1.3+t*4))
        ctx.move_to(xx-w, yy)
        ctx.rel_line_to(w, -1.4-1.7*d)
        ctx.rel_line_to(w, 1.4+1.7*d)
        ctx.rel_line_to(-w, 1.5+d)
        ink(ctx, hue if d < .53 else 'fd971f', .87-.55*d)
        ctx.fill()


def lake(ctx, t, y, sun, motion):
    ctx.rectangle(0, y, 1920, 420)
    ink(ctx, '191c1c')
    ctx.fill()
    ctx.move_to(0, y)
    ctx.line_to(1920, y)
    stroke(ctx, 'ac93bb', 2, .62)
    reflection(ctx, t, sun, y+2, 190, 1, 'f92672')
    # Lights in the houses on the far shore.
    for j in range(12):
        x = 1180 + 140*j + 15*sin(j*9) - motion*.85
        if x < -80 or x > 2010 or j in (2, 3, 4, 5, 9, 10, 11):
            continue
        ctx.save()
        ctx.translate(x, y-3)
        ctx.scale(.66+.16*(j%4), .66+.16*(j%4))
        ctx.rectangle(-34, -30, 68, 30)
        ink(ctx, '252426')
        ctx.fill()
        ctx.move_to(-48, -28)
        ctx.curve_to(-15, -30, -15, -47, 0, -57)
        ctx.curve_to(15, -47, 15, -30, 48, -28)
        ctx.close_path()
        ink(ctx, '131619')
        ctx.fill_preserve()
        stroke(ctx, 'df8b45', 1.1, .64)
        for dx in [-24, -14, -4, 6, 16]:
            ctx.rectangle(dx, -22, 8, 16)
        ink(ctx, 'fd971f', .88)
        ctx.fill()
        ctx.restore()
        reflection(ctx, t, x, y+3, 30, .39, 'fb8e26')
    for i in range(85):
        x = (i*921.46-motion*1.26+32*sin(i+t*2))%2440-260
        yy = y+8+2*i+5*sin(i*6+t*3)
        w = 8+85*(1+cos(i*78+t*2))
        ctx.move_to(x-w, yy)
        ctx.rel_curve_to(w*.9, -3, w, 5, 2*w, 0)
        stroke(ctx, '66d9ef', .8+i/80, .13+.16*cos(i)**2)
    for i in range(3):
        span = [820, 700, 580][i]
        for n in range(-1, 5):
            x = n*span+span*.5-(motion*(1.1+i*.49)+i*456+t*41)%span
            yy = y+146+60*i+8*sin(i+.003*motion)
            wave(ctx, x, yy, span, 45+15*i, t, i)


def wave(ctx, x, y, w, h, t, row):
    ctx.save()
    ctx.translate(x,y)
    ctx.scale(w/650,h/60)
    # Each swell meets its neighbours with a horizontal tangent.
    crest = -58+9*sin(t*4+row)
    ctx.move_to(0,0)
    ctx.curve_to(190,0,254,crest,340,crest)
    ctx.curve_to(414,crest,409,0,650,0)
    ctx.line_to(650,135)
    ctx.line_to(0,135)
    ink(ctx, '151a1f')
    ctx.fill()
    for j in range(5):
        x1 = 340+17*j
        ctx.move_to(0,8*j)
        ctx.curve_to(190,8*j,254,crest+11*j,x1,crest+11*j)
        ctx.curve_to(x1+74,crest+11*j,409+22*j,8*j,650,8*j)
        stroke(ctx,'66d9ef', 4.8 if not j else 2.2, .95 if not j else .65/j)
    for j in range(32):
        a = 232+5*j
        b = crest+.002*(340-a)**2-3*sin(j*2+t*4)
        dot(ctx,a,b,4.8+2.6*cos(j*41))
        dot(ctx,a+5,b-8-6*sin(t*5+j),1.6+.8*cos(j))
    ink(ctx,'75e2f2')
    ctx.fill()
    ctx.restore()


def landscape(ctx, t, k, motion, sun):
    if k <= .001:
        return
    y = 824 + 630*(1-k)
    ctx.save()
    ctx.set_line_join(cairo.LINE_JOIN_ROUND)
    # Irregular violet foothills behind the broad snow cap.
    ctx.move_to(-10, y)
    for x in range(-10, 1931, 5):
        w = x+motion*.23
        ctx.line_to(x, y-124-50*sin(w*.01)-29*sin(w*.018)-8*sin(w*.062)-5*sin(w*.131))
    ctx.line_to(1930,y)
    ink(ctx,'413451')
    ctx.fill_preserve()
    stroke(ctx,'ae81ff',2,.78)
    mountain(ctx, 1770-motion*.41, y, .96, 41)
    for layer in range(3):
        shore(ctx, motion, y, layer)
    lake(ctx, t, y, sun, motion)
    if motion < 740:
        bough(ctx, 128-motion*.90, y-185, 1.12)
    if motion > 1440:
        bough(ctx, 1920+(.89*(2290-motion)), y-248, -1.12)
    ctx.restore()


def bough(ctx, x, y, scale):
    """A windswept pine. Reuse the same branches as they pass the camera."""
    ctx.save()
    ctx.translate(x, y)
    ctx.scale(scale, abs(scale))
    ctx.set_line_cap(cairo.LINE_CAP_ROUND)
    rng = Random(312)
    # Trunk, with a slash of orange light catching the bark.
    ctx.move_to(-95, 520)
    ctx.curve_to(57, 426, 56, 340, 22, 279)
    ctx.curve_to(-27, 154, 154, 203, 227, 39)
    ctx.curve_to(193, 190, 13, 174, 69, 283)
    ctx.curve_to(143, 380, 79, 422, 63, 524)
    ink(ctx, '17181a')
    ctx.fill_preserve()
    stroke(ctx,'dd762e',3)
    for i in range(9):
        ctx.move_to(9+i*5,491)
        ctx.curve_to(96+i*4,362,46+i*5,348,31+i*4,281)
        stroke(ctx,'c18358',rng.uniform(1,3),rng.uniform(.14,.53))
    for x0,y0,dx,dy,span in [(66,321,170,253,94),(23,231,-96,112,141),
                              (107,157,353,124,109),(184,115,123,12,125),
                              (220,55,309,8,104),(318,136,440,89,64),
                              (54,285,265,333,77)]:
        ctx.move_to(x0,y0)
        ctx.curve_to(x0+30,y0-66,dx-38,dy+66,dx,dy)
        stroke(ctx, 'f38e33', 15, .76)
        ctx.move_to(x0,y0)
        ctx.curve_to(x0+30,y0-68,dx-38,dy+64,dx,dy-2)
        stroke(ctx, '131717', 13)
        for i in range(7):
            bx = dx+(i-3)*span*.29
            by = dy-20+abs(i-3)*9+rng.uniform(-14,6)
            ctx.move_to(dx,dy+8)
            ctx.line_to(bx,by)
            stroke(ctx,'141915',6)
            for j in range(18):
                angle = rng.uniform(-1.32,1.32)
                l = rng.uniform(.12,.36)*span
                xx, yy = bx+sin(angle)*l, by-cos(angle)*l
                ctx.move_to(bx, by+6)
                ctx.curve_to(bx,by,(xx+bx)*.5,yy+13,xx,yy)
                stroke(ctx, '293523', 6.8)
                ctx.move_to(xx,yy)
                ctx.rel_line_to(-sin(angle)*l*.61, cos(angle)*l*.65)
                stroke(ctx, 'a6e22e', rng.uniform(1.4,4.0), rng.uniform(.45,.98))
    ctx.restore()
