// Decodificador de SDATA (GPIO32) tipo WS281x con filtro de rebotes
#define PIN 32
#define MAXS 512
rmt_data_t buf[MAXS];
uint16_t segDur[MAXS * 2]; uint8_t segLvl[MAXS * 2];
uint8_t bytes[64], lastBytes[64]; int lastNB = -1;
uint32_t hist[32];
uint32_t frames = 0, lastHist = 0;

void setup() {
  Serial.begin(115200);
  delay(300);
  if (!rmtInit(PIN, RMT_RX_MODE, RMT_MEM_NUM_BLOCKS_8, 10000000)) Serial.println("ERROR rmtInit");
  rmtSetRxMaxThreshold(PIN, 500);  // 50 us sin cambios = fin de trama (reset WS281x)
  Serial.println("DECODER listo en GPIO32");
}

void loop() {
  size_t n = MAXS;
  if (!rmtRead(PIN, buf, &n, 200)) return;
  frames++;
  // aplanar a segmentos nivel/duracion
  int m = 0;
  for (size_t i = 0; i < n; i++) {
    if (buf[i].duration0) { segLvl[m] = buf[i].level0; segDur[m++] = buf[i].duration0; }
    if (buf[i].duration1) { segLvl[m] = buf[i].level1; segDur[m++] = buf[i].duration1; }
  }
  // quitar rebotes: segmento <=2 ticks (0.2us) se funde con vecinos
  int k = 0;
  for (int i = 0; i < m; i++) {
    if (segDur[i] <= 2 && k > 0 && i + 1 < m) {
      segDur[k - 1] += segDur[i] + segDur[i + 1]; i++; continue;
    }
    if (k > 0 && segLvl[k - 1] == segLvl[i]) { segDur[k - 1] += segDur[i]; continue; }
    segLvl[k] = segLvl[i]; segDur[k++] = segDur[i];
  }
  // bits: cada pulso alto es un bit; histograma de su duracion
  int nb = 0; memset(bytes, 0, sizeof(bytes));
  for (int i = 0; i < k; i++) {
    if (segLvl[i] != 1) continue;
    uint16_t h = segDur[i];
    hist[h < 31 ? h : 31]++;
    if (nb < 64 * 8) { if (h >= 8) bytes[nb / 8] |= (0x80 >> (nb % 8)); nb++; }
  }
  int nB = nb / 8;
  if (millis() - lastHist > 5000) {
    lastHist = millis();
    Serial.printf("HIST tramas=%lu alto(x0.1us):", frames);
    for (int i = 0; i < 32; i++) if (hist[i]) Serial.printf(" %d:%lu", i, hist[i]);
    Serial.println();
  }
  if (nB != lastNB || memcmp(bytes, lastBytes, nB)) {
    Serial.printf("FRAME bits=%d bytes=%d :", nb, nB);
    for (int i = 0; i < nB; i++) Serial.printf(" %02X", bytes[i]);
    Serial.println();
    memcpy(lastBytes, bytes, nB); lastNB = nB;
  }
}
