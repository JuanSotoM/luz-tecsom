// Lector de pulsos en 2 pines (SDATA y KEY) con RMT - ESP32 (DevKit / WROVER-E)
#define MAX_SYM 256
const int PINS[2] = {32, 33};
const char* NAMES[2] = {"SDATA(GPIO32)", "KEY(GPIO33)"};
rmt_data_t buf[MAX_SYM];
volatile uint32_t edges[2] = {0, 0};
void IRAM_ATTR isr0() { edges[0]++; }
void IRAM_ATTR isr1() { edges[1]++; }
uint32_t lastEdges[2] = {0, 0};
uint32_t lastPrint = 0;

void setup() {
  Serial.begin(115200);
  delay(300);
  for (int p = 0; p < 2; p++) {
    if (!rmtInit(PINS[p], RMT_RX_MODE, RMT_MEM_NUM_BLOCKS_2, 10000000))  // 0.1 us por tick
      Serial.printf("ERROR rmtInit %s\n", NAMES[p]);
    rmtSetRxMaxThreshold(PINS[p], 30000);  // 3 ms sin cambios = fin de trama
  }
  attachInterrupt(PINS[0], isr0, CHANGE);
  attachInterrupt(PINS[1], isr1, CHANGE);
  Serial.printf("Escuchando pulsos en %s y %s\n", NAMES[0], NAMES[1]);
}

void dump(int p, size_t n) {
  Serial.printf("\n[%s] Trama: %u pulsos\nRAW (nivel:us): ", NAMES[p], (unsigned)n);
  for (size_t i = 0; i < n && i < 24; i++)
    Serial.printf("%d:%.1f/%d:%.1f  ", buf[i].level0, buf[i].duration0 / 10.0,
                                       buf[i].level1, buf[i].duration1 / 10.0);
  Serial.print("\nBytes: ");
  uint8_t b = 0; int bits = 0;
  for (size_t i = 0; i < n; i++) {
    b = (b << 1) | (buf[i].duration0 > buf[i].duration1);
    if (++bits == 8) { Serial.printf("%02X ", b); b = 0; bits = 0; }
  }
  Serial.println();
}

void loop() {
  if (millis() - lastPrint > 500) {
    lastPrint = millis();
    for (int p = 0; p < 2; p++) {
      if (edges[p] != lastEdges[p]) {
        Serial.printf("[%s] cambios: +%lu (nivel ahora=%d)\n", NAMES[p], edges[p] - lastEdges[p], digitalRead(PINS[p]));
        lastEdges[p] = edges[p];
      }
    }
  }
  for (int p = 0; p < 2; p++) {
    size_t n = MAX_SYM;
    if (rmtRead(PINS[p], buf, &n, 20)) dump(p, n);
  }
}
