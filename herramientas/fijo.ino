// Las 2 tiras (GPIO32 y GPIO33) siempre del mismo color fijo.
// Cambia COLOR_R/G/B y BRILLO y vuelve a subir.
#include <Adafruit_NeoPixel.h>
#define N 30
#define COLOR_R 255
#define COLOR_G 150
#define COLOR_B 60
#define BRILLO  60     // 0-255
Adafruit_NeoPixel t1(N, 32, NEO_GRB + NEO_KHZ800);
Adafruit_NeoPixel t2(N, 33, NEO_GRB + NEO_KHZ800);

void pintar() {
  t1.fill(t1.Color(COLOR_R, COLOR_G, COLOR_B));
  t2.fill(t2.Color(COLOR_R, COLOR_G, COLOR_B));
  t1.show(); t2.show();
}

void setup() {
  Serial.begin(115200); delay(300);
  t1.begin(); t2.begin();
  t1.setBrightness(BRILLO); t2.setBrightness(BRILLO);
  pintar();
  Serial.println("FIJO: ambas tiras mismo color");
}

void loop() {
  delay(10000);   // repinta cada 10 s solo por si algun LED pierde el dato
  pintar();
}
