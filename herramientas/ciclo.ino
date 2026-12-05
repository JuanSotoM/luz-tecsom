// Bucle: rojo 5 s -> verde 5 s -> azul 5 s -> blanco 5 s -> el blanco se apaga gradualmente en 5 s -> repite
// Las 2 tiras (GPIO32 y GPIO33). Salida RMT con tiempos del controlador original (~570 kHz).
// Niveles como la app: colores a 0xD5, blanco a 0xA7.
#define N 30
#define NIVEL  0xD5
#define BLANCO 0xA7
#define T0H 5
#define T0L 11
#define T1H 10
#define T1L 8
#define CUADRO_MS 20          // se reenvia la trama cada 20 ms (50 por segundo)
const int PINS[2] = {32, 33};
rmt_data_t sym[N * 24];
uint8_t grb[N * 3];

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

void color(uint8_t r, uint8_t g, uint8_t b) {
  for (int i = 0; i < N; i++) { grb[i * 3] = g; grb[i * 3 + 1] = r; grb[i * 3 + 2] = b; }
  enviar(PINS[0]); enviar(PINS[1]);
}

void mantener(uint8_t r, uint8_t g, uint8_t b, uint32_t ms, const char* nombre) {
  Serial.println(nombre);
  uint32_t t0 = millis();
  while (millis() - t0 < ms) { color(r, g, b); delay(CUADRO_MS); }
}

void desvanecerBlanco(uint32_t ms) {
  Serial.println("APAGANDO");
  uint32_t t0 = millis(), t;
  while ((t = millis() - t0) < ms) {
    uint8_t v = BLANCO - (uint32_t)BLANCO * t / ms;      // baja lineal, como la app
    color(v, v, v);
    delay(CUADRO_MS);
  }
  color(0, 0, 0);
}

void setup() {
  Serial.begin(115200); delay(300);
  for (int p = 0; p < 2; p++) rmtInit(PINS[p], RMT_TX_MODE, RMT_MEM_NUM_BLOCKS_2, 10000000);
  Serial.println("CICLO listo");
}

void loop() {
  mantener(NIVEL, 0, 0, 5000, "ROJO");
  mantener(0, NIVEL, 0, 5000, "VERDE");
  mantener(0, 0, NIVEL, 5000, "AZUL");
  mantener(BLANCO, BLANCO, BLANCO, 5000, "BLANCO");
  desvanecerBlanco(5000);
}
