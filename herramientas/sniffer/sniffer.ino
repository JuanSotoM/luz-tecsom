// Lector de SDATA y KEY para ESP32-CAM
#define PIN_SDATA 13
#define PIN_KEY   14
#define MAX_SYM   256

rmt_data_t buf[MAX_SYM];
volatile bool keyChanged = false;
void IRAM_ATTR onKey() { keyChanged = true; }

void setup() {
  Serial.begin(115200);
  delay(500);
  if (!rmtInit(PIN_SDATA, RMT_RX_MODE, RMT_MEM_NUM_BLOCKS_4, 10000000))  // 1 tick = 0.1 us
    Serial.println("ERROR: rmtInit");
  rmtSetRxMaxThreshold(PIN_SDATA, 2000);  // 200 us sin cambios = fin de trama
  pinMode(PIN_KEY, INPUT);
  attachInterrupt(PIN_KEY, onKey, CHANGE);
  Serial.printf("Escuchando... SDATA=GPIO%d KEY=GPIO%d (KEY=%d)\n", PIN_SDATA, PIN_KEY, digitalRead(PIN_KEY));
}

void loop() {
  if (keyChanged) { keyChanged = false; Serial.printf("KEY = %d\n", digitalRead(PIN_KEY)); }

  size_t n = MAX_SYM;
  if (rmtRead(PIN_SDATA, buf, &n, 100)) {
    Serial.printf("\nTrama: %u pulsos\nRAW (nivel:us): ", (unsigned)n);
    for (size_t i = 0; i < n && i < 16; i++)
      Serial.printf("%d:%.1f/%d:%.1f  ", buf[i].level0, buf[i].duration0 / 10.0,
                                         buf[i].level1, buf[i].duration1 / 10.0);
    Serial.print("\nBytes: ");
    uint8_t b = 0; int bits = 0;
    for (size_t i = 0; i < n; i++) {
      b = (b << 1) | (buf[i].duration0 > buf[i].duration1);  // alto largo = 1
      if (++bits == 8) { Serial.printf("%02X ", b); b = 0; bits = 0; }
    }
    Serial.println();
  }
}
