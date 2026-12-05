// Lector de tiempos WS281x en GPIO32 (tira 1) y GPIO33 (tira 2). Solo escucha.
// Cada 2 s alterna de canal e imprime estadisticas. 1 tick = 0.1 us.
#define MAXS 256
const int PINS[2] = {32, 33};
const char* NOM[2] = {"T1(GPIO32)", "T2(GPIO33)"};
rmt_data_t buf[MAXS];
uint16_t d[MAXS * 2]; uint8_t lv[MAXS * 2];

struct Est { uint32_t n; uint32_t suma; uint16_t mn, mx;
  void reset(){ n=0; suma=0; mn=65535; mx=0; }
  void add(uint16_t v){ n++; suma+=v; if(v<mn)mn=v; if(v>mx)mx=v; }
  float prom(){ return n ? (float)suma/n/10.0 : 0; } };

void setup() {
  Serial.begin(115200); delay(300);
  for (int p = 0; p < 2; p++) {
    rmtInit(PINS[p], RMT_RX_MODE, RMT_MEM_NUM_BLOCKS_4, 10000000);
    rmtSetRxMaxThreshold(PINS[p], 500);   // 50 us de silencio = fin de trama
  }
  Serial.println("TIEMPOS listo (GPIO32 y GPIO33)");
}

void medir(int p) {
  Est t0h, t0l, t1h, t1l, per, sym; t0h.reset(); t0l.reset(); t1h.reset(); t1l.reset(); per.reset(); sym.reset();
  uint32_t tramas = 0, prevFin = 0, perMin = 0xFFFFFFFF, perSum = 0, perN = 0;
  uint8_t muestra[6] = {0}; int nMuestra = 0;
  uint32_t t0 = millis();
  while (millis() - t0 < 2000) {
    size_t n = MAXS;
    if (!rmtRead(PINS[p], buf, &n, 100)) continue;
    uint32_t fin = micros();
    tramas++; sym.add(n);
    if (prevFin) { uint32_t dt = fin - prevFin; if (dt < perMin) perMin = dt; perSum += dt; perN++; }
    prevFin = fin;
    // aplanar y fundir rebotes (<=2 ticks)
    int m = 0;
    for (size_t i = 0; i < n; i++) {
      if (buf[i].duration0) { lv[m] = buf[i].level0; d[m++] = buf[i].duration0; }
      if (buf[i].duration1) { lv[m] = buf[i].level1; d[m++] = buf[i].duration1; }
    }
    int k = 0;
    for (int i = 0; i < m; i++) {
      if (d[i] <= 2 && k > 0 && i + 1 < m) { d[k-1] += d[i] + d[i+1]; i++; continue; }
      if (k > 0 && lv[k-1] == lv[i]) { d[k-1] += d[i]; continue; }
      lv[k] = lv[i]; d[k++] = d[i];
    }
    // pares alto+bajo
    int bit = 0; uint8_t b = 0;
    for (int i = 0; i + 1 < k; i++) {
      if (lv[i] != 1 || lv[i+1] != 0) continue;
      uint16_t h = d[i], l = d[i+1];
      if (l > 30) continue;                      // bajo largo = fin de trama, no es bit
      bool uno = h >= 8;
      if (uno) { t1h.add(h); t1l.add(l); } else { t0h.add(h); t0l.add(l); }
      per.add(h + l);
      if (tramas == 1 && nMuestra < 6) { b = (b << 1) | uno; if (++bit == 8) { muestra[nMuestra++] = b; bit = 0; b = 0; } }
    }
  }
  Serial.printf("\n== %s  tramas en 2s: %lu", NOM[p], tramas);
  if (!tramas) { Serial.println("  (sin senal)"); return; }
  Serial.printf("  | periodo trama: min %.2f ms, prom %.2f ms (~%.0f Hz)\n",
    perMin / 1000.0, perN ? perSum / 1000.0 / perN : 0, perN ? 1e6 * perN / perSum : 0);
  Serial.printf("  bit0: alto %.2f us [%.1f-%.1f]  bajo %.2f us [%.1f-%.1f]  (n=%lu)\n",
    t0h.prom(), t0h.mn/10.0, t0h.mx/10.0, t0l.prom(), t0l.mn/10.0, t0l.mx/10.0, t0h.n);
  Serial.printf("  bit1: alto %.2f us [%.1f-%.1f]  bajo %.2f us [%.1f-%.1f]  (n=%lu)\n",
    t1h.prom(), t1h.mn/10.0, t1h.mx/10.0, t1l.prom(), t1l.mn/10.0, t1l.mx/10.0, t1h.n);
  Serial.printf("  periodo de bit: %.2f us [%.1f-%.1f] -> %.0f kHz | simbolos/trama: %.0f (max %u, captura limitada a %d)\n",
    per.prom(), per.mn/10.0, per.mx/10.0, per.prom() ? 1000.0 / per.prom() : 0, (float)sym.suma / sym.n, sym.mx, MAXS);
  Serial.printf("  primeros bytes (GRB): %02X %02X %02X  %02X %02X %02X\n", muestra[0], muestra[1], muestra[2], muestra[3], muestra[4], muestra[5]);
}

void loop() { medir(0); medir(1); }
