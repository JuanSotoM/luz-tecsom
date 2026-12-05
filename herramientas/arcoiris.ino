// Arcoiris que recorre las 2 tiras (GPIO32 y GPIO33), mismo patron en ambas
#include <Adafruit_NeoPixel.h>
#define N 30
#define BRILLO 120          // 0-255; bajo para no exigir de mas a la fuente
#define VELOCIDAD 256       // cuanto avanza el tono por cuadro
Adafruit_NeoPixel t1(N, 32, NEO_GRB + NEO_KHZ800);
Adafruit_NeoPixel t2(N, 33, NEO_GRB + NEO_KHZ800);
uint16_t tono0 = 0;

void setup() {
  Serial.begin(115200); delay(300);
  t1.begin(); t2.begin();
  t1.setBrightness(BRILLO); t2.setBrightness(BRILLO);
  Serial.println("ARCOIRIS listo");
}

void loop() {
  for (int i = 0; i < N; i++) {
    uint16_t tono = tono0 + (uint32_t)i * 65536 / N;     // un arcoiris completo a lo largo de la tira
    uint32_t c = t1.gamma32(t1.ColorHSV(tono, 255, 255));
    t1.setPixelColor(i, c);
    t2.setPixelColor(i, c);
  }
  t1.show(); t2.show();
  tono0 += VELOCIDAD;
  delay(20);   // ~50 cuadros por segundo
}
