import os, sys, termios, time, fcntl, struct
dur = float(sys.argv[1]) if len(sys.argv) > 1 else 120
fd = os.open('/dev/ttyACM0', os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
a = termios.tcgetattr(fd); a[0]=0; a[1]=0; a[3]=0
a[2] = termios.CS8 | termios.CREAD | termios.CLOCAL; a[4]=a[5]=termios.B115200
termios.tcsetattr(fd, termios.TCSANOW, a)
TIOCMBIS, TIOCMBIC, RTS, DTR = 0x5416, 0x5417, 0x004, 0x002
fcntl.ioctl(fd, TIOCMBIC, struct.pack('I', DTR | RTS)); time.sleep(0.05)
fcntl.ioctl(fd, TIOCMBIS, struct.pack('I', RTS)); time.sleep(0.1)   # reset
fcntl.ioctl(fd, TIOCMBIC, struct.pack('I', RTS | DTR))              # liberar: corre normal
print("captura iniciada", flush=True)
end = time.time() + dur
while time.time() < end:
    try:
        d = os.read(fd, 4096)
        if d: print(d.decode(errors="replace"), end="", flush=True)
    except BlockingIOError: pass
    time.sleep(0.05)
print("\n--- fin captura ---")
