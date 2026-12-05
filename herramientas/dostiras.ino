// Dos salidas independientes: GPIO32 -> tira 1 (SDATA), GPIO33 -> tira 2 (via LV2/HV2, cable "KEY")
#include <Adafruit_NeoPixel.h>
#define N 30
Adafruit_NeoPixel tira1(N, 32, NEO_GRB + NEO_KHZ800);
Adafruit_NeoPixel tira2(N, 33, NEO_GRB + NEO_KHZ800);

void setup() {
  Serial.begin(115200);
  delay(300);
  tira1.begin(); tira2.begin();
  tira1.setBrightness(40); tira2.setBrightness(40);
  Serial.println("DOS TIRAS: GPIO32 rojo, GPIO33 azul");
}

void loop() {
  tira1.fill(tira1.Color(255, 0, 0));
  tira2.fill(tira2.Color(0, 0, 255));
  tira2.setPixelColor(0, tira2.Color(0, 255, 0));   // primer LED de la tira 2 en verde
  tira1.show(); tira2.show();
  delay(500);
}
