# what colours arrive as video: takes the first pictures, reads the raw values of the patches (patches.py) and turns them
# into colours by hand (bt709, limited range), so that no decoder's own opinion about colours gets in between
import sys, subprocess, rfb
C = [(0, 0, 0), (16, 16, 16), (64, 64, 64), (128, 128, 128), (255, 255, 255), (220, 40, 40), (40, 180, 60), (40, 70, 220)]
path, label = sys.argv[1:3]; k = []
c = rfb.C(path, [50, 0, -224, -308, -223, -32 + int(sys.argv[3] if len(sys.argv) > 3 else 9)]); c.ask(0)
while not k or not len(k[-1]): c.update(k); c.ask(0)
d = b''.join(k); W, H = c.w, c.h
p = subprocess.run(['ffmpeg', '-v', 'error', '-f', 'h264', '-i', '-', '-frames:v', '1', '-f', 'rawvideo', '-pix_fmt', 'yuv420p', '-'], input=d, capture_output=True).stdout
worst = 0; out = []
for i, want in enumerate(C):
    x = int((i + .5) * W / 8); y = H // 2
    Y = p[y * W + x]; U = p[W * H + (y // 2) * (W // 2) + x // 2]; V = p[W * H * 5 // 4 + (y // 2) * (W // 2) + x // 2]
    l = (Y - 16) * 255 / 219; u = (U - 128) * 255 / 224; v = (V - 128) * 255 / 224
    got = [min(255, max(0, round(a))) for a in (l + 1.5748 * v, l - .1873 * u - .4681 * v, l + 1.8556 * u)]
    worst = max(worst, max(abs(a - b) for a, b in zip(got, want))); out.append('%3d,%3d,%3d' % tuple(got))
print(f'{label:12} worst {worst:3}  ' + ' | '.join(out), flush=True); sys.exit(worst > 4)
