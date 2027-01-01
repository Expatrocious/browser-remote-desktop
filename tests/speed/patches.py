# in a terminal: eight known colours side by side, for comparing what arrives at the other end
import os, sys, time
C = [(0, 0, 0), (16, 16, 16), (64, 64, 64), (128, 128, 128), (255, 255, 255), (220, 40, 40), (40, 180, 60), (40, 70, 220)]
sz = os.get_terminal_size(); w = sz.columns // 8
line = ''.join(f'\x1b[48;2;{r};{g};{b}m' + ' ' * w for r, g, b in C) + '\x1b[0m'
sys.stdout.write('\x1b[?25l\x1b[H' + '\r\n'.join([line] * (sz.lines - 1))); sys.stdout.flush(); time.sleep(1e6)
