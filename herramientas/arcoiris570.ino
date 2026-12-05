// Arcoiris con salida RMT propia imitando los tiempos del controlador original (~570 kHz)
// Medido del original: bit0 = alto 0.45us / bajo 1.1us ; bit1 = alto 0.95us / bajo 0.93us
#include <Adafruit_NeoPixel.h>     // solo para ColorHSV y gamma32
#define N 30
#define BRILLO 120                 // 0-255
#define VELOCIDAD 48
// ticks de 0.1 us (RMT a 10 MHz)
#define T0H 5
#define T0L 11
#define T1H 10
#define T1L 8
const int PINS[2] = {32, 33};
rmt_data_t sym[N * 24];
uint8_t grb[N * 3];
uint16_t tono0 = 0;

void enviar(int pin) {
  int k = 0;
  for (int i = 0; i < N * 3; i++)
    for (int b = 7; b >= 0; b--) {
      bool uno = (grb[i] >> b) & 1;
      sym[k].level0 = 1; sym[k].duration0 = uno ? T1H : T0H;
      sym[k].level1 = 0; sym[k].duration1 = uno ? T1L : T0L;
      k++;
    }
  rmtWrite(pin, sym, k, RMT_WAIT_FOR_EVER);
}

void setup() {
  Serial.begin(115200); delay(300);
  for (int p = 0; p < 2; p++) {
    if (!rmtInit(PINS[p], RMT_TX_MODE, RMT_MEM_NUM_BLOCKS_2, 10000000)) Serial.printf("ERROR rmtInit %d\n", PINS[p]);
    digitalWrite(PINS[p], LOW);
  }
  Serial.println("ARCOIRIS 570kHz listo");
}

void loop() {
  for (int i = 0; i < N; i++) {
    uint16_t tono = tono0 + (uint32_t)i * 65536 / N;
    uint32_t c = Adafruit_NeoPixel::gamma32(Adafruit_NeoPixel::ColorHSV(tono, 255, 255));
    uint8_t r = (c >> 16) & 0xFF, g = (c >> 8) & 0xFF, b = c & 0xFF;
    grb[i * 3 + 0] = (uint16_t)g * BRILLO / 255;
    grb[i * 3 + 1] = (uint16_t)r * BRILLO / 255;
    grb[i * 3 + 2] = (uint16_t)b * BRILLO / 255;
  }
  enviar(PINS[0]);
  enviar(PINS[1]);
  tono0 += VELOCIDAD;
  delay(20);   // ~44 cuadros/s; el reset (>50 us) queda de sobra
}
