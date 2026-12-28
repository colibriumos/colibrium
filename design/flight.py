"""Colibrium flight. Run python3 design/flight.py from the project root.
Add --monokai for the night flight.
Requires Pycairo, ffmpeg with libx264. Pass times in seconds to render stills.
"""
import argparse
import sys
import random
import subprocess
from pathlib import Path
from math import sin, cos, pi, exp
import cairo

night = False
logo = cairo.ImageSurface.create_from_png('assets/logo.png')


def clamp(v):
    return min(1, max(0, v))


def ease(t, a, b):
    u = clamp((t - a) / (b - a))
    return u*u*(3-2*u)


def mix(a, b, t):
    return a+(b-a)*t


def tween(a, b, t):
    return [mix(i, j, t) for i, j in zip(a, b)]


def rgb(h):
    return [int(h[i:i+2], 16)/255 for i in (0, 2, 4)]


def color(h, alpha=1):
    if isinstance(h, cairo.Pattern):
        c.set_source(h)
    else:
        c.set_source_rgba(*(rgb(h) if isinstance(h, str) else h), clamp(alpha))


def gradient(x, y, xx, yy, *colors):
    g = cairo.LinearGradient(x, y, xx, yy)
    for i, col in enumerate(colors):
        g.add_color_stop_rgb(i/(len(colors)-1), *(rgb(col) if isinstance(col,str) else col))
    return g


def fill(col, a=1):
    if isinstance(col,cairo.Pattern) and a < 1:
        c.save()
        c.clip()
        c.set_source(col)
        c.paint_with_alpha(a)
        c.restore()
    else:
        color(col,a)
        c.fill()


def disc(x, y, r, col, a=1):
    c.new_sub_path()
    c.arc(x, y, r, 0, 2*pi)
    fill(col, a)


def path(points):
    c.move_to(*points[:2])
    for j in range(2, len(points), 6):
        c.curve_to(*points[j:j+6])


def ribbon(x, y, w, h, a):
    c.save()
    c.translate(x,y)
    c.scale(w,h)
    path([0,0, .22,-.12,.27,-.08,.35,-.48, .43,-1,.47,-.2,.52,-.42,
          .68,-1.8,.7,-.25,.81,-.24, .85,-.1,.94,-.1,1,0, .82,.08,.21,.05,0,0])
    fill('fff8dc',a)
    c.restore()


def pine(x,y,h):
    c.move_to(x,y-h)
    for side in [-1,1]:
        for k in range(1,7):
            r = side*h*(.018*k+.018)
            c.line_to(x+r,y-h+h*k*.15)
            c.line_to(x+r*.31,y-h+h*k*.113)
        c.line_to(x+side*1.5,y+3)
        c.line_to(x,y+3)
        c.close_path()
        c.move_to(x,y-h)


def ridge(left, y, height, length, col1, col2, seed, forest):
    rng = random.Random(seed)
    freqs = [(rng.random()*6, 2**i*(.8+rng.random()*.4), .5**(.88*i)) for i in range(8)]
    def line(x):
        return y + height*sum(amp*sin(x/length*f+d) for d,f,amp in freqs)
    x0 = int(left//6)*6-12
    c.save()
    c.translate(-left,0)
    c.move_to(x0,1600)
    for x in range(x0,x0+1960,6):
        c.line_to(x,line(x))
    c.line_to(x0+1960,1600)
    g = gradient(0,y-height,0,y+height*1.6,col1,col2)
    fill(g)
    if forest:
        for x in range(x0,x0+1960,6):
            h = (sin(x*149.07)+sin(x*1.094)+2.45)*forest
            pine(x,line(x)+7,h+8)
        fill(g)
    c.restore()


def scene(t, k, motion):
    if night:
        monokai.sky(c,t,k,motion)
    else:
        base = 'fff5dc'
        sky = gradient(0,0,0,860, *[tween(rgb(base),rgb(col),k) for col in
                                     ('ffb486','ffe4aa','fff3cd','ffcd95')])
        color(sky)
        c.paint()
    # The mark's crescent fills into a sun as the silhouette separates.
    if t<2.55:
        travel = -1570*ease(t,.88,2.82)
    else:
        travel = 1590*(1-ease(t,2.36,4.40))
    sx = 953 + travel*(.78 if night else 1)
    sy = 539 - 133*k
    s = .79-.099*k
    red = tween(rgb('fa472e'),rgb('ff593b'),k)
    c.save()
    c.translate(sx,sy)
    c.scale(s,s)
    c.translate(-332,-339)
    glow = cairo.RadialGradient(332,339,252,332,339,830)
    # The two paths exchange the sun off screen. Fade its wider halo first.
    halo = .23*k*ease(abs(t-2.55),0,.35) if night else .34*k
    glow.add_color_stop_rgba(0,1,.10 if night else .66,.28,halo)
    glow.add_color_stop_rgba(1,1,.78,.46,0)
    disc(332,339,830,glow)
    if not night:
        disc(332,339,302, 'ffb255', .22*k)
        disc(332,339,276, 'fff5bf', .35*k)
    p = ease(t,.72,1.06)*(1-ease(t,4.1,4.42))
    crescent = [557,247, 527,138,423,80,332,80, 189,80,73,196,73,339,
                73,482,189,598,332,598, 418,598,495,556,542,489,
                483,548,397,562,340,486, 256,380,373,242,557,247]
    circle = [568,232,527,140,435,80,332,80,189,80,73,196,73,339,
              73,482,189,598,332,598,418,598,495,556,542,490,
              574,446,591,393,591,339,591,302,583,265,568,232]
    path(tween(crescent,circle,p))
    if night:
        fill(gradient(0,120,0,595,'f92672','f92672','ff385d','fd971f'))
    else:
        fill(gradient(0,100,0,593,red,tween(red,rgb('ff9247'),k)))
    c.restore()
    if night:
        monokai.landscape(c,t,k,motion,sx)
        return
    if k<.0001:
        return
    for n,(x,y,w,h) in enumerate([(90,240,380,18),(880,340,540,24),(1700,425,430,19),
            (2200,210,630,26),(380,484,410,28),(1320,156,280,11),(2160,559,260,12),
            (560,218,180,8),(1210,515,720,40),(2510,338,600,30)]):
        xx = (x-motion*(.7+n*.047)+780)%3100-780
        ribbon(xx,y+60*(1-k),w,h,.73*k)
        ribbon(xx+.2*w,y+16+60*(1-k),w*.85,h*.11,.7*k)
    # Tiny sunlit motes at different depths.
    for i in range(48):
        xx = (i*1321.38-motion*(.56+i*.022))%2080-80
        yy = 340+270*sin(i*13.13+t*.42)
        r = 1.8+1.1*cos(i*3.08)
        disc(xx,yy,r,'fffefa',k*(.42+.4*sin(i+t*3)))
    # Layered moving ridges, independently timed so the horizon opens out.
    for i,(y,h,w,a,b,f) in enumerate([
            (664,82,244,'f99768','ffd5a1',0), (770,80,223,'dc6356','ffbe81',0),
            (844,74,266,'a34250','f28a63',1.7), (955,80,223,'612b46','bd4a4a',5),
            (1084,62,187,'2a192f','51203c',16)]):
        appear = ease(t,.77+i*.045,1.64+i*.067)*(1-ease(t,3.27-i*.033,4.42-i*.027))
        if appear>0:
            ridge(motion*[.44,.69,1.13,1.73,2.82][i],
                  y+750*(1-appear),h,w,a,b,27+i,f)


# One contour from the original crest over the bill and around the chest
# to the lower tail, then back along the fork and nape.
rest = [217,245,
        296,199,357,171,402,178,
        434,181,463,201,483,218,
        539,229,595,264,608,320,
        546,304,509,304,470,311,
        403,324,346,369,338,425,
        328,493,383,541,460,538,
        363,569,246,493,230,401,
        214,425,204,462,208,491,
        151,378,208,299,330,246,
        294,229,254,230,217,245]
soar = [289,286,
        352,284,373,244,425,248,
        452,249,470,260,486,277,
        529,281,611,296,656,320,
        584,314,517,323,475,327,
        431,342,423,390,365,412,
        291,440,210,408,144,412,
        73,416,17,439,-71,447,
        20,412,54,391,89,381,
        162,366,235,332,375,289,
        346,295,320,292,289,286]
bill0 = [421,298,443,278,465,254,487,232,541,243,594,276,606,318,553,297,491,289,421,298]
bill1 = [442,311,452,304,474,292,489,287,542,292,618,310,653,319,566,311,497,312,442,311]


def body(t, p, phase):
    pts=tween(rest,soar,p)
    # Curl the tip around the belly before the long tail straightens.
    curl=4*p*(1-p)
    pts[36:50]=tween(pts[36:50],
                     [204,449,154,452,84,420,45,360,63,370,120,372,149,355],curl)
    tail = p*(sin(phase-.92)*10+sin(4*t)*8)
    for i in range(32,50,2):
        pts[i+1] += tail*clamp((250-pts[i])/250)
    if p>.26:
        # Forked tail and the far rectrices.
        c.save()
        c.translate(231,365)
        c.rotate(.06*sin(phase-.5)+.07*sin(t*5))
        tail_fan=ease(p,.26,1)
        c.scale(tail_fan,tail_fan)
        path([56,5,-46,35,-173,-8,-279,-42,-228,9,-140,65,33,28])
        fill(gradient(-225,0,10,0,'fd971f','f92672','432349') if night else
             gradient(-225,0,10,0,'ef4431','64243d','27182e'))
        path([16,0,-83,21,-210,-21,-297,-54,-192,20,-111,48,33,29])
        fill('f92672' if night else '39203a')
        path([35,-8,-14,10,-119,12,-225,0,-161,44,-52,40,41,21])
        fill('9d4aaf' if night else '70253d')
        c.restore()
    path(pts)
    if night:
        c.set_line_width(4.4)
        c.set_line_join(cairo.LINE_JOIN_ROUND)
        color('fdf1be',p*.94)
        c.stroke_preserve()
    c.save()
    c.clip()
    base, tones = (('21221e', ('383248','21202d','12131b')) if night else
                   ('2a182b', ('402139','29172f','191128')))
    color(gradient(264,254,306,440,*[tween(rgb(base),rgb(s),p) for s in tones]))
    c.paint()
    # Throat and breast markings stay inside the moving contour.
    path([263,429,366,421,372,354,438,330,460,321,485,320,504,321,
          445,387,397,481,263,429])
    fill(gradient(387,329,412,418,'fd971f','f92672','ac3f91') if night else
         gradient(387,329,412,418,'ffcc69','fc5330','ab2f40'),p)
    path([299,425,392,401,388,354,457,338,421,370,406,427,299,425])
    fill('fff1be',p*.9)
    path([285,284,376,289,386,210,489,274,421,241,397,312,285,284])
    fill('66d9ef' if night else 'b63a42',p*.86 if night else p*.82)
    path([43,424,154,396,229,392,272,396,178,395,129,431,43,424])
    fill('f92672' if night else 'f34934',p)
    c.restore()
    path(tween(bill0,bill1,p))
    fill(gradient(476,273,485,333,'fbe8c5',tween(rgb('fbe8c5'),rgb('ffc35c'),p)))
    eye_x,eye_y=mix(420.6,431,p),mix(234.2,282,p)
    blink=1-.96*exp(-((t-.43)/.046)**2)-.96*exp(-((t-4.57)/.046)**2)
    c.save()
    c.translate(eye_x,eye_y)
    c.scale(1,blink)
    disc(0,0,14.7-3*p,'e6db74' if night else 'f7bf1a')
    disc(2,-.2,6.8,'251328',p)
    disc(4,-3,2.3,'fffad8',p)
    c.restore()


def wing(p,phase,side,amplitude):
    if p<.001:
        return
    c.save()
    c.translate(321,355 if side==-1 else 334)
    c.scale(p,p)
    # A spanwise delay bends the hand on stroke reversal. Varying sweep and
    # foreshortening separate the two wrists as the bird banks.
    def project(x,r):
        f = r/442
        ang = phase - .57*f*f
        beat = cos(ang)*amplitude
        theta = .22 + 1.12*beat + (1-amplitude)*.28
        sweep = .46*side-.24 + .115*sin(ang)*amplitude
        return (x+r*sweep*(1.1-.38*abs(beat)),
                -r*sin(theta)+side*r*.13*cos(theta)+x*.085)
    def pen(coords):
        x,y=coords[:2]
        c.move_to(*project(x,y))
        for j in range(2,len(coords),6):
            a,b,d,e,f,g=coords[j:j+6]
            for step in range(1,18):
                u=step/17
                v=1-u
                px=v**3*x + 3*v*v*u*a + 3*u*u*v*d + u**3*f
                py=v**3*y + 3*v*v*u*b + 3*u*u*v*e + u**3*g
                c.line_to(*project(px,py))
            x,y=f,g
    near = side==-1
    def shade(a,b,d,e,mono):
        if night:
            stops = mono[0] if near else mono[1]
        else:
            stops = (a,b) if near else (d,e)
        return gradient(*project(0,0),*project(-105,433),*stops)
    # Secondary fan then individual primaries, longest feather at the front.
    pen([-40,0,-91,1,-150,17,-163,50,
         -198,161,-178,285,-111,415,
         -57,315,7,131,9,20])
    fill(shade('31162e','bf3045','572339','fa6a3c',
               (('1e4050','82dbbc'),('45286b','e78dfd'))))
    for i in range(9):
        u=i/8
        tx=-189-26*sin(u*pi)+78*u**4
        r=57+379*u
        pen([-20,11,-7,r*.54,tx+62,r*.93,tx,r,
             tx+2,r*.76,-144+100*u,r*.23,-77,3])
        fill(shade('3b1a33',['a72c43','da3e41','f2543c'][i%3],
                   '52203a',['8e2b46','b63949','d94a47'][i%3],
                   (('214651',('66d9ef','93eabe','a6e22e')[i%3]),
                    ('462566',('ae81ff','f97ac7','ffa2be')[i%3]))))
        pen([-92,19,-124,r*.44,tx+32,r*.82,tx,r,
             tx+4,r*.76,-140+77*u,r*.23,-92,19])
        fill('192135' if night else '441c37',.54)
    pen([-100,-3,-151,65,-139,156,-105,225,
         -79,302,-80,364,-97,444,
         -11,368,32,224,44,119,50,64,45,12,12,-2,
         -7,-13,-48,-10,-100,-3])
    fill(shade('341932','f74e32','5b213c','fd7740',
               (('145266','66d9ef','a6e22e'),('612e89','ae81ff','f9abff'))))
    pen([-114,12,-129,93,-47,246,-97,444,
         -30,329,1,245,9,164,5,89,-33,29,-114,12])
    fill(shade('31162d','af2642','522039','d6413e',
               (('202334','1e6e83','66d9ef'),('462452','7051ae','ae81ff'))))
    pen([-110,2,-75,45,-61,127,-65,186,-23,114,-1,82,23,47,
         -4,7,-61,-29,-110,2])
    fill(shade('29162d','ad2c42','441e36','ab3144',
               (('222332','257790'),('3a244d','8553bf'))))
    pen([26,58,16,178,-12,248,-55,343,19,261,54,107,26,58])
    fill(shade('cd3240','ffb450','e84c33','ffbb55',
               (('a6e22e','e6db74'),('ff589a','ffd4de'))))
    c.restore()


def bird(t):
    start = ease(t,.65,1.40)
    stop = ease(t,3.84,4.51)
    p = start*(1-stop)
    k = ease(t,.68,1.64)*(1-ease(t,3.42,4.47))
    motion = 2380*ease(t,.75,4.32)
    scene(t,k,motion)
    # Slow the wing cycle for a short glide at the bottom of the dive.
    phase = (t-1.33)*2*pi*2.38
    phase -= 2*pi*1.17*ease(t,2.21,2.98)
    amp=1-.90*ease(t,2.1,2.53)*(1-ease(t,2.81,3.16))
    spread=ease(t,.82,1.35)*(1-ease(t,3.78,4.28))
    dip = 27*exp(-((t-.72)/.18)**2)
    x = 960+74*ease(t,.56,1.63)-301*ease(t,1.63,2.76)+278*ease(t,2.76,3.91)-51*ease(t,3.91,4.5)
    y = 540+dip-72*ease(t,.77,1.68)+148*ease(t,1.68,2.70)-194*ease(t,2.7,3.65)+118*ease(t,3.65,4.51)
    y += 15*amp*spread*cos(phase-1.04)
    a = .11*exp(-((t-.7)/.16)**2) - .32*ease(t,.75,1.3)+.4*ease(t,1.3,2.17)-.41*ease(t,2.35,3.18)+.42*ease(t,3.25,4.05)-.09*ease(t,4.03,4.5)
    a += .038*spread*amp*sin(phase)
    s = .79-.14*ease(t,.72,1.70)+.26*ease(t,1.72,2.75)-.30*ease(t,2.75,3.8)+.18*ease(t,3.8,4.52)
    c.save()
    c.translate(x,y)
    c.scale(s,s)
    c.rotate(a)
    c.translate(-340,-340)
    wing(spread,phase,1,amp)
    body(t,p,phase)
    wing(spread,phase,-1,amp)
    c.restore()
    original=1-ease(t,.14,.35)+ease(t,4.68,4.88)
    if not night and original>0:
        color('fff5dc',original)
        c.paint()
        c.save()
        c.translate(960,540)
        c.scale(.79,.79)
        c.translate(-340,-340)
        c.set_source_surface(logo)
        c.paint_with_alpha(original)
        c.restore()


def frame(t,w):
    global c
    surface=cairo.ImageSurface(cairo.FORMAT_RGB24,w,w*9//16)
    c=cairo.Context(surface)
    c.scale(w/1920,w/1920)
    bird(t)
    surface.flush()
    return surface


def shutter(t,w):
    # Integrate three samples across a short shutter, especially for the
    # nearby tree line and the wing tips on fast downstrokes.
    if t < .76 or t > 4.4:
        return frame(t,w)
    result=cairo.ImageSurface(cairo.FORMAT_RGB24,w,w*9//16)
    ctx=cairo.Context(result)

    for i, offset in enumerate([-1/420,0,1/420],1):
        ctx.set_source_surface(frame(t+offset,w))
        ctx.paint_with_alpha(1/i)
    result.flush()
    return result


if __name__=='__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--monokai', action='store_true', help='Render the Monokai night flight')
    parser.add_argument('seconds', nargs='*', type=float, help='Render just these times as stills')
    options = parser.parse_args()
    night = options.monokai
    if night:
        import monokai
    suffix = '-monokai' if night else ''
    if options.seconds:
        out = Path('target/flight' + suffix)
        out.mkdir(parents=True, exist_ok=True)
        for sec in options.seconds:
            frame(sec,960).write_to_png(str(out/f'{sec:05.2f}.png'))
    else:
        w=3840
        fps=60
        args=['ffmpeg','-loglevel','error','-y','-f','rawvideo','-pixel_format','bgr0',
              '-video_size',f'{w}x{w*9//16}','-framerate',str(fps),'-i','-',
              '-vf','scale=out_color_matrix=bt709,format=yuv420p',
              '-c:v','libx264','-crf','15','-preset','veryfast',
              '-color_primaries','bt709','-color_trc','bt709','-colorspace','bt709',
              '-movflags','+faststart',f'design/colibrium-flight{suffix}.mp4']
        with subprocess.Popen(args,stdin=subprocess.PIPE) as proc:
            for f in range(5*fps):
                image = shutter(f/fps,w)
                proc.stdin.write(image.get_data())
        sys.exit(proc.returncode)
