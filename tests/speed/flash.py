# in a terminal: whole window changes colour every 0.41 s; the exact time of each change goes to a file
import sys,time,os
f=open(sys.argv[1],'w',buffering=1); sz=os.get_terminal_size(); i=0
sys.stdout.write('\x1b[?25l')
while 1:
    i+=1; c=(40,160)[i%2]; sys.stdout.write(f'\x1b[H\x1b[48;2;{c};60;90m'+('x'*sz.columns+'\r\n')*(sz.lines-1)); sys.stdout.flush(); f.write(f'{time.time()}\n'); time.sleep(.41)
