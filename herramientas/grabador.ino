// Grabador de tramas WS281x. Solo escucha. Serial a 921600.
// Canal por defecto: GPIO32 (tira 1). Enviar '1' o '2' por serial para cambiar a GPIO32 / GPIO33.
// Salida:  F <ms> <pin> <bits> <hex GRB...>   (solo cuando la trama cambia)
//          S <ms> <pin> tramas=<n> cambios=<n> per_ms=<prom>   (cada 1 s)
#define MAXS 512
rmt_data_t buf[MAXS];
uint16_t d[MAXS * 2]; uint8_t lv[MAXS * 2];
uint8_t by[MAXS / 8 + 1], prevBy[MAXS / 8 + 1]; int prevNB = -1;
int pin = 32;
uint32_t tramas = 0, cambios = 0, tLast = 0, prevFin = 0, perSum = 0, perN = 0;

void iniciar(int p) {
  if (pin != p) rmtDeinit(pin);
  pin = p;
  rmtInit(pin, RMT_RX_MODE, RMT_MEM_NUM_BLOCKS_8, 10000000);
  rmtSetRxMinThreshold(pin, 2);      // filtro de rebotes por hardware (~0.2 us)
  rmtSetRxMaxThreshold(pin, 500);    // 50 us de silencio = fin de trama
  prevNB = -1;
  Serial.printf("C %lu canal GPIO%d\n", millis(), pin);
}

void setup() {
  Serial.begin(921600); delay(300);
  iniciar(32);
  Serial.println("GRABADOR listo");
}

void loop() {
  if (Serial.available()) { char c = Serial.read(); if (c == '1') iniciar(32); if (c == '2') iniciar(33); }
  size_t n = MAXS;
  if (rmtRead(pin, buf, &n, 50)) {
    uint32_t fin = micros();
    if (prevFin) { perSum += fin - prevFin; perN++; }
    prevFin = fin; tramas++;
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
    int nb = 0; memset(by, 0, sizeof(by));
    for (int i = 0; i < k; i++) {
      if (lv[i] != 1) continue;
      if (nb < MAXS) { if (d[i] >= 8) by[nb / 8] |= (0x80 >> (nb % 8)); nb++; }
    }
    int nB = nb / 8;
    if (nB != prevNB || memcmp(by, prevBy, nB)) {
      cambios++;
      Serial.printf("F %lu %d %d ", millis(), pin, nb);
      for (int i = 0; i < nB; i++) Serial.printf("%02X", by[i]);
      Serial.println();
      memcpy(prevBy, by, nB); prevNB = nB;
    }
  }
  if (millis() - tLast >= 1000) {
    tLast = millis();
    Serial.printf("S %lu %d tramas=%lu cambios=%lu per_ms=%.2f\n", tLast, pin, tramas, cambios, perN ? perSum / 1000.0 / perN : 0);
    tramas = cambios = perSum = perN = 0; prevFin = 0;
  }
}
