// Sirena de policia rojo/azul en las 2 tiras (GPIO32 y GPIO33)
// Salida RMT propia con los tiempos del controlador original (~570 kHz) y nivel de color 0xD5 como la app.
// Cada tira: mitad roja (LEDs 0-14) y mitad azul (15-29). La tira 2 va en espejo.
// Ciclo: mitad roja destella 3 veces -> mitad azul destella 3 veces -> toda la tira en blanco destella 3 veces.
#define N 30
#define NIVEL 0xD5
#define BLANCO 0xA7      // la app usa A7 A7 A7 para el blanco
#define T0H 5
#define T0L 11
#define T1H 10
#define T1L 8
#define DESTELLO_ON  60    // ms
#define DESTELLO_OFF 50    // ms
const int PINS[2] = {32, 33};
rmt_data_t sym[N * 24];
uint8_t grb[2][N * 3];

void enviar(int t) {
  int k = 0;
  for (int i = 0; i < N * 3; i++)
    for (int b = 7; b >= 0; b--) {
      bool uno = (grb[t][i] >> b) & 1;
      sym[k].level0 = 1; sym[k].duration0 = uno ? T1H : T0H;
      sym[k].level1 = 0; sym[k].duration1 = uno ? T1L : T0L;
      k++;
    }
  rmtWrite(PINS[t], sym, k, RMT_WAIT_FOR_EVER);
}

// rojo y azul: que mitades encender
void pintar(bool rojo, bool azul) {
  for (int t = 0; t < 2; t++)
    for (int i = 0; i < N; i++) {
      bool mitadRoja = (t == 0) ? (i < N / 2) : (i >= N / 2);   // tira 2 en espejo
      bool on = mitadRoja ? rojo : azul;
      uint8_t g = 0, r = 0, b = 0;
      if (on) { if (mitadRoja) r = NIVEL; else b = NIVEL; }
      grb[t][i * 3] = g; grb[t][i * 3 + 1] = r; grb[t][i * 3 + 2] = b;
    }
  enviar(0); enviar(1);
}

void pintarBlanco(bool on) {
  for (int t = 0; t < 2; t++)
    for (int i = 0; i < N * 3; i++) grb[t][i] = on ? BLANCO : 0;
  enviar(0); enviar(1);
}

void destellosBlancos(int veces) {
  for (int v = 0; v < veces; v++) {
    pintarBlanco(true); delay(40);
    pintarBlanco(false); delay(60);
  }
}

void destellos(bool rojo, bool azul, int veces) {
  for (int v = 0; v < veces; v++) {
    pintar(rojo, azul); delay(DESTELLO_ON);
    pintar(false, false); delay(DESTELLO_OFF);
  }
}

void setup() {
  Serial.begin(115200); delay(300);
  for (int p = 0; p < 2; p++) rmtInit(PINS[p], RMT_TX_MODE, RMT_MEM_NUM_BLOCKS_2, 10000000);
  Serial.println("SIRENA lista");
}

void loop() {
  destellos(true, false, 3); delay(80);
  destellos(false, true, 3); delay(80);
  destellosBlancos(3);       delay(120);
}
