#!/usr/bin/env python3
# Uso: analizar.py <log> <t_inicio> [t_fin]   -> resume patron, colores y ritmo de un tramo
import sys
from collections import Counter
log, t0 = sys.argv[1], float(sys.argv[2]); t1 = float(sys.argv[3]) if len(sys.argv) > 3 else 1e20
rows = []
for l in open(log, errors='replace'):
    p = l.split()
    if len(p) < 6 or p[1] != 'F': continue
    try: t = float(p[0])
    except ValueError: continue
    if not (t0 <= t < t1): continue
    h = p[5]; rows.append((t, [h[i:i+6] for i in range(0, len(h) - 5, 6)]))
print('tramas que cambiaron:', len(rows))
if not rows: sys.exit()
pats = Counter(''.join('#' if any(int(x[j:j+2], 16) > 0x40 for j in (0, 2, 4)) else ('+' if x != '000000' else '.') for x in l) for _, l in rows)
for s, c in pats.most_common(6): print(f'{c:5d} {s}')
print('colores GRB:', Counter(x for _, l in rows for x in l if x != '000000').most_common(6))
dt = [rows[i+1][0] - rows[i][0] for i in range(len(rows) - 1)]
if dt:
    dt.sort(); print('intervalo entre cambios: mediana %.3f min %.3f max %.3f s' % (dt[len(dt)//2], dt[0], dt[-1]))
