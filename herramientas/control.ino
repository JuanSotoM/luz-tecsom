// Control de la tira WS2812 (GRB, 800 kHz) por GPIO32 -> convertidor LV1 -> HV1 -> SDATA
#include <Adafruit_NeoPixel.h>
#define PIN 32
#define N   150          // de sobra: los LEDs que no existan simplemente se ignoran
Adafruit_NeoPixel tira(N, PIN, NEO_GRB + NEO_KHZ800);

void color(uint8_t r, uint8_t g, uint8_t b, const char* nombre) {
  Serial.printf("Color: %s\n", nombre);
  tira.fill(tira.Color(r, g, b)); tira.show(); delay(2000);
}

void setup() {
  Serial.begin(115200);
  delay(300);
  tira.begin();
  tira.setBrightness(40);   // brillo bajo para no exigir corriente
  Serial.println("CONTROL listo en GPIO32");
}

void loop() {
  color(255, 0, 0, "ROJO");
  color(0, 255, 0, "VERDE");
  color(0, 0, 255, "AZUL");
  color(255, 255, 255, "BLANCO");
  // punto que recorre la tira para contar LEDs
  Serial.println("Recorrido: un LED a la vez");
  for (int i = 0; i < N; i++) {
    tira.clear(); tira.setPixelColor(i, tira.Color(0, 255, 0)); tira.show();
    if (i % 10 == 0) Serial.printf("LED %d\n", i);
    delay(80);
  }
  tira.clear(); tira.show(); delay(1000);
}
