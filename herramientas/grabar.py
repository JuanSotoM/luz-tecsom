#!/usr/bin/env python3
# Graba la salida del grabador.ino con hora de la PC. Uso: grabar.py <segundos> <archivo> [puerto]
import os, sys, termios, time, fcntl, struct
dur, salida = float(sys.argv[1]), sys.argv[2]
port = sys.argv[3] if len(sys.argv) > 3 else '/dev/ttyACM0'
fd = os.open(port, os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
a = termios.tcgetattr(fd); a[0]=0; a[1]=0; a[3]=0
a[2] = termios.CS8 | termios.CREAD | termios.CLOCAL; a[4]=a[5]=termios.B921600
termios.tcsetattr(fd, termios.TCSANOW, a)
TIOCMBIS, TIOCMBIC, RTS, DTR = 0x5416, 0x5417, 0x004, 0x002
fcntl.ioctl(fd, TIOCMBIC, struct.pack('I', DTR | RTS)); time.sleep(0.05)
fcntl.ioctl(fd, TIOCMBIS, struct.pack('I', RTS)); time.sleep(0.1)
fcntl.ioctl(fd, TIOCMBIC, struct.pack('I', RTS | DTR))
# canal: archivo de control opcional <salida>.canal con '1' o '2'
ctl = salida + '.canal'; ultimo = None
buf = b''; fin = time.time() + dur
with open(salida, 'a') as f:
    f.write(f"# inicio {time.strftime('%H:%M:%S')}\n"); f.flush()
    while time.time() < fin:
        try:
            if os.path.exists(ctl):
                c = open(ctl).read().strip()
                if c in ('1', '2') and c != ultimo: os.write(fd, c.encode()); ultimo = c
        except OSError: pass
        try: buf += os.read(fd, 65536)
        except BlockingIOError: time.sleep(0.01)
        while b'\n' in buf:
            line, buf = buf.split(b'\n', 1)
            f.write(f"{time.time():.3f} " + line.decode(errors='replace').strip() + "\n")
        f.flush()
    f.write(f"# fin {time.strftime('%H:%M:%S')}\n")
