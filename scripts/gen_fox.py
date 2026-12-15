#!/usr/bin/env python3
"""生成原创小狐狸分层 PNG（仅用 Python 标准库，CC0）。

用法：python3 -B scripts/gen_fox.py [--preview 输出目录]
产物：assets/demo/fox/images/ 下六张透明 PNG，每逻辑像素 2 个图片像素。
几何常量与 assets/demo/fox/character.ron 的对齐点、关节位置一一对应。
--preview 另把静止姿态和挥手姿态合成到指定目录，只用于人工查看。
"""

import math
import os
import struct
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "assets", "demo", "fox", "images")
S = 2  # 每逻辑像素的图片像素

ORANGE = (236, 132, 58)
SHADE = (205, 98, 40)
CREAM = (255, 244, 228)
SOCK = (74, 50, 44)
SOCK_LIGHT = (104, 74, 64)
LINE = (92, 44, 26)
DARK = (40, 26, 24)
PAD = (240, 160, 160)
BLUSH = (246, 150, 140)
INK = (43, 30, 30)


# ---------- 有向距离（逻辑单位） ----------

def circle(cx, cy, r):
    return lambda x, y: math.hypot(x - cx, y - cy) - r


def ellipse(cx, cy, rx, ry):
    def f(x, y):
        px, py = (x - cx) / rx, (y - cy) / ry
        k0 = math.hypot(px, py)
        k1 = math.hypot(px / rx, py / ry)
        return k0 * (k0 - 1.0) / k1 if k1 > 1e-9 else -min(rx, ry)
    return f


def capsule(ax, ay, bx, by, ra, rb=None):
    rb = ra if rb is None else rb
    dx, dy = bx - ax, by - ay
    ll = dx * dx + dy * dy

    def f(x, y):
        t = max(0.0, min(1.0, ((x - ax) * dx + (y - ay) * dy) / ll))
        return math.hypot(x - ax - t * dx, y - ay - t * dy) - (ra + (rb - ra) * t)
    return f


def polygon(points, round_=0.0):
    n = len(points)

    def f(x, y):
        d = (x - points[0][0]) ** 2 + (y - points[0][1]) ** 2
        s = 1.0
        j = n - 1
        for i in range(n):
            vi, vj = points[i], points[j]
            ex, ey = vj[0] - vi[0], vj[1] - vi[1]
            wx, wy = x - vi[0], y - vi[1]
            t = max(0.0, min(1.0, (wx * ex + wy * ey) / (ex * ex + ey * ey)))
            bx, by = wx - ex * t, wy - ey * t
            d = min(d, bx * bx + by * by)
            c1 = y >= vi[1]
            c2 = y < vj[1]
            c3 = ex * wy > ey * wx
            if (c1 and c2 and c3) or (not c1 and not c2 and not c3):
                s = -s
            j = i
        return s * math.sqrt(d) - round_
    return f


def union(*fs, k=0.0):
    def f(x, y):
        d = fs[0](x, y)
        for g in fs[1:]:
            e = g(x, y)
            if k > 0:
                h = max(k - abs(d - e), 0.0) / k
                d = min(d, e) - h * h * k * 0.25
            else:
                d = min(d, e)
        return d
    return f


def inter(a, b):
    return lambda x, y: max(a(x, y), b(x, y))


def minus(a, b):
    return lambda x, y: max(a(x, y), -b(x, y))


def grow(a, w):
    return lambda x, y: a(x, y) - w


def ring(a, w):
    return lambda x, y: abs(a(x, y)) - w / 2


def arc(cx, cy, r, a0, a1, w):
    """圆弧线段，角度按 Y 向下的画面坐标，单位度。"""
    def f(x, y):
        ang = math.degrees(math.atan2(y - cy, x - cx))
        lo, hi = min(a0, a1), max(a0, a1)
        while ang < lo:
            ang += 360
        if ang <= hi:
            return abs(math.hypot(x - cx, y - cy) - r) - w / 2
        ends = [(cx + r * math.cos(math.radians(a)), cy + r * math.sin(math.radians(a))) for a in (a0, a1)]
        return min(math.hypot(x - ex, y - ey) for ex, ey in ends) - w / 2
    return f


# ---------- 画布 ----------

class Canvas:
    """逻辑区域 [x0, x0+w) × [y0, y0+h)，按 S 倍像素保存直通 RGBA 浮点。"""

    def __init__(self, x0, y0, w, h):
        self.x0, self.y0 = x0, y0
        self.width, self.height = int(w * S), int(h * S)
        self.px = [[0.0, 0.0, 0.0, 0.0] for _ in range(self.width * self.height)]

    def paint(self, sdf, color, alpha=1.0, clip=None):
        for j in range(self.height):
            y = self.y0 + (j + 0.5) / S
            row = j * self.width
            for i in range(self.width):
                x = self.x0 + (i + 0.5) / S
                d = sdf(x, y)
                if clip is not None:
                    d = max(d, clip(x, y))
                cov = 0.5 - d * S
                if cov <= 0:
                    continue
                a = min(cov, 1.0) * alpha
                p = self.px[row + i]
                out = a + p[3] * (1 - a)
                for c in range(3):
                    p[c] = (color[c] * a + p[c] * p[3] * (1 - a)) / out
                p[3] = out

    def outlined(self, sdf, color, width=1.6, line=LINE):
        self.paint(grow(sdf, width), line)
        self.paint(sdf, color)

    def save(self, name):
        raw = bytearray()
        for j in range(self.height):
            raw.append(0)
            for i in range(self.width):
                p = self.px[j * self.width + i]
                raw.extend(round(max(0, min(255, v))) for v in p[:3])
                raw.append(round(p[3] * 255))
        write_png(os.path.join(OUT, name), self.width, self.height, bytes(raw))
        return self.width, self.height


def write_png(path, width, height, raw, mode="wb"):
    def chunk(tag, data):
        body = tag + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(raw, 9))
    png += chunk(b"IEND", b"")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, mode) as f:
        f.write(png)


# ---------- 部件（各自关节的局部坐标） ----------
# 躯干关节位于坐姿臀部中心。肘关节在躯干空间 ELBOW，腕关节在肘空间 (0, -WRIST)。
ELBOW = (46.0, -54.0)
WRIST = 32.0
EYES = (0.0, -126.0)


def body():
    c = Canvas(-100, -206, 200, 236)
    tail = union(*[circle(-30 - 46 * math.sin(t * 2.4), 12 - 92 * t,
                          5 + 15 * math.sin(min(t * 1.25, 1) * math.pi) ** 0.7)
                   for t in [i / 40 for i in range(41)]], k=8)
    tail_tip = circle(-70, -96, 36)
    torso = union(ellipse(0, -34, 42, 50), ellipse(0, -8, 50, 28), k=14)
    head = union(ellipse(0, -122, 47, 37),
                 polygon([(-40, -128), (-58, -104), (-30, -100)], 3),
                 polygon([(40, -128), (58, -104), (30, -100)], 3), k=8)
    ear_l = polygon([(-44, -138), (-12, -154), (-40, -194)], 5)
    ear_r = polygon([(44, -138), (12, -154), (40, -194)], 5)
    far_arm = capsule(-30, -76, -14, -44, 8.5, 8)
    upper = capsule(28, -86, ELBOW[0], ELBOW[1], 9, 8.5)
    feet = union(ellipse(-24, 16, 19, 10), ellipse(24, 16, 19, 10))
    silhouette = union(tail, torso, head, ear_l, ear_r, far_arm, upper, feet)

    c.paint(grow(silhouette, 1.8), LINE)
    # 尾巴在身体后方
    c.paint(tail, ORANGE)
    c.paint(tail, SHADE, 0.55, clip=grow(circle(-20, -20, 30), 0))
    c.paint(tail_tip, CREAM, clip=tail)
    c.paint(ring(inter(tail_tip, tail), 1.2), LINE, 0.5, clip=tail)
    c.paint(grow(torso, 1.8), LINE)
    c.paint(torso, ORANGE)
    c.paint(ellipse(0, -28, 25, 33), CREAM, clip=torso)
    c.paint(ellipse(34, -30, 16, 38), SHADE, 0.35, clip=torso)
    c.paint(grow(feet, 1.8), LINE)
    c.paint(feet, SOCK)
    for fx in (-24, 24):
        for dx in (-7, 0, 7):
            c.paint(capsule(fx + dx, 12, fx + dx, 20, 0.7), SOCK_LIGHT)
    # 远侧手臂搭在肚子上
    c.paint(grow(far_arm, 1.6), LINE)
    c.paint(far_arm, ORANGE)
    c.paint(circle(-13, -42, 8.6), SOCK, clip=grow(far_arm, 0.5))
    # 近侧上臂，肘部在前臂图片下方
    c.paint(grow(upper, 1.6), LINE)
    c.paint(upper, ORANGE)
    c.paint(capsule(33, -80, ELBOW[0], ELBOW[1], 4, 4), SHADE, 0.35, clip=upper)
    # 头和耳
    for ear, inner, tip in ((ear_l, [(-38, -143), (-19, -152), (-36, -182)], (-40, -194)),
                            (ear_r, [(38, -143), (19, -152), (36, -182)], (40, -194))):
        c.paint(grow(ear, 1.8), LINE)
        c.paint(ear, ORANGE)
        c.paint(circle(tip[0], tip[1] + 6, 15), SOCK, clip=ear)
        c.paint(polygon(inner, 3), CREAM, 0.9, clip=circle(tip[0], tip[1] + 22, 40))
    c.paint(grow(head, 1.8), LINE)
    c.paint(head, ORANGE)
    face = union(ellipse(0, -104, 30, 18), circle(-22, -108, 16), circle(22, -108, 16),
                 polygon([(-48, -110), (-30, -100), (-34, -114)], 2),
                 polygon([(48, -110), (30, -100), (34, -114)], 2), k=8)
    c.paint(face, CREAM, clip=head)
    for cx in (-29, 29):
        c.paint(ellipse(cx, -113, 6.5, 3.8), BLUSH, 0.65)
    c.paint(ellipse(0, -112, 6.5, 4.6), DARK)
    c.paint(ellipse(-1.6, -113.6, 2, 1.2), (110, 90, 90), 0.9)
    c.paint(arc(-3.4, -106.5, 3.4, 0, 180, 1.3), DARK)
    c.paint(arc(3.4, -106.5, 3.4, 0, 180, 1.3), DARK)
    c.paint(capsule(0, -108, 0, -106, 0.65), DARK)
    return c.save("body.png")


def forearm():
    c = Canvas(-11, -43, 22, 54)
    arm = capsule(0, 0, 0, -WRIST, 8, 7)
    c.outlined(arm, ORANGE)
    c.paint(capsule(3.5, -2, 3.5, -WRIST + 4, 2.6), SHADE, 0.45, clip=arm)
    c.paint(arm, SOCK, clip=lambda x, y: -(y + 20))
    c.paint(capsule(-6, -21, 6, -21, 0.7), SOCK, 0.6, clip=arm)
    return c.save("forearm.png")


def fist():
    c = Canvas(-13, -22, 26, 28)
    shape = union(circle(0, -9, 9.5), circle(0, 0, 6.5), k=4)
    c.outlined(shape, SOCK, line=DARK)
    for dx in (-4.2, 0.0, 4.2):
        c.paint(capsule(dx, -17, dx, -12.5, 0.65), DARK, 0.8)
    c.paint(arc(0, -9, 6.5, 200, 250, 1.3), SOCK_LIGHT, 0.9)
    return c.save("fist.png")


def open_paw():
    c = Canvas(-17, -28, 34, 34)
    fingers = [(13.5 * math.sin(math.radians(a)), -11 - 13.5 * math.cos(math.radians(a)))
               for a in (-54, -18, 18, 54)]
    shape = union(ellipse(0, -10, 9.5, 9), circle(0, 0, 6.5),
                  *[circle(x, y, 4.6) for x, y in fingers], k=3.5)
    c.outlined(shape, SOCK, line=DARK)
    c.paint(union(ellipse(0, -8.5, 5.2, 4.2), circle(-3, -11, 2.6), circle(3, -11, 2.6), k=1.5), PAD)
    for x, y in fingers:
        c.paint(circle(x * 1.02, y - 0.6, 2.2), PAD)
    return c.save("open.png")


def eyes(closed):
    c = Canvas(-28, -137, 56, 22)
    for cx in (-17, 17):
        if closed:
            c.paint(arc(cx, EYES[1] - 4.5, 7, 35, 145, 2.4), INK)
        else:
            c.paint(ellipse(cx, EYES[1], 6, 7.6), INK)
            c.paint(circle(cx + 2.1, EYES[1] - 2.9, 2.2), (255, 255, 255))
            c.paint(circle(cx - 2.2, EYES[1] + 3.2, 1.0), (255, 255, 255), 0.7)
    return c.save("eyes-closed.png" if closed else "eyes-open.png")


# ---------- 预览（仅人工查看） ----------

def read_png(path):
    with open(path, "rb") as f:
        data = f.read()
    pos, idat, w, h = 8, b"", 0, 0
    while pos < len(data):
        n = struct.unpack(">I", data[pos:pos + 4])[0]
        tag = data[pos + 4:pos + 8]
        body = data[pos + 8:pos + 8 + n]
        if tag == b"IHDR":
            w, h = struct.unpack(">II", body[:8])
        elif tag == b"IDAT":
            idat += body
        pos += 12 + n
    raw = zlib.decompress(idat)
    rows, stride = [], w * 4
    for j in range(h):
        assert raw[j * (stride + 1)] == 0
        rows.append(raw[j * (stride + 1) + 1:(j + 1) * (stride + 1)])
    return w, h, rows


def preview(out_dir):
    # 与 character.ron 一致：附件对齐点（图片像素）
    parts = {
        "body": ((200, 412), "body.png"),
        "forearm": ((22, 86), "forearm.png"),
        "fist": ((26, 44), "fist.png"),
        "open": ((34, 56), "open.png"),
        "eyes": ((56, 274), "eyes-open.png"),
        "closed": ((56, 274), "eyes-closed.png"),
    }
    images = {k: (a, read_png(os.path.join(OUT, f))) for k, (a, f) in parts.items()}
    W, H, scale = 420, 300, 1.2

    def rot(a, x, y):
        c, s = math.cos(a), math.sin(a)
        return (c * x - s * y, s * x + c * y)

    for name, elbow_deg, wrist_deg, hand, eye in (("rest", 0, 0, "fist", "eyes"),
                                                   ("wave", 20, 30, "open", "closed"),
                                                   ("wag", 20, -30, "open", "eyes")):
        canvas = [[(40, 46, 60)] * W for _ in range(H)]
        root = (W / 2, 250)
        e, w_ = math.radians(elbow_deg), math.radians(wrist_deg)
        ex, ey = ELBOW
        wx, wy = rot(e, 0, -WRIST)
        layers = [("body", (0, 0), 0), (eye, (0, 0), 0), ("forearm", (ex, ey), e),
                  (hand, (ex + wx, ey + wy), e + w_)]
        for key, (jx, jy), ang in layers:
            (ax, ay), (iw, ih, rows) = images[key]
            for j in range(H):
                for i in range(W):
                    lx, ly = (i - root[0]) / scale - jx, (j - root[1]) / scale - jy
                    lx, ly = rot(-ang, lx, ly)
                    u, v = int(lx * S + ax), int(ly * S + ay)
                    if 0 <= u < iw and 0 <= v < ih:
                        r, g, b, a = rows[v][u * 4:u * 4 + 4]
                        if a:
                            t = a / 255
                            bg = canvas[j][i]
                            canvas[j][i] = tuple(round(c * t + d * (1 - t)) for c, d in zip((r, g, b), bg))
        raw = bytearray()
        for row in canvas:
            raw.append(0)
            for p in row:
                raw.extend(p)
                raw.append(255)
        path = os.path.join(out_dir, f"preview-{name}.png")
        # 预览写到调用者给的目录，只独占新建，已有同名文件时报错而不覆盖。
        write_png(path, W, H, bytes(raw), mode="xb")
        print(path)


def main():
    for f in (body, forearm, fist, open_paw):
        print(f.__name__, f())
    print("eyes", eyes(False), eyes(True))
    if "--preview" in sys.argv:
        preview(sys.argv[sys.argv.index("--preview") + 1])


if __name__ == "__main__":
    main()
