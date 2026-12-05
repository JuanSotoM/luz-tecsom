//! Motor de efectos: lógica pura, determinista en función de (estado, tiempo).
//! Sin dependencias de ESP-IDF. Ver docs/TAREA.md §4.2.
//!
//! Orden del escalado de cada canal: efecto → `brillo` global (y nivel del
//! desvanecido de encendido/apagado) → tope (`NIVEL_MAX_COLOR`, o
//! `NIVEL_MAX_BLANCO` si r == g == b).
//!
//! Velocidad (0-100, 50 = nominal): los tiempos nominales se multiplican por un
//! factor que interpola linealmente 4× (velocidad 0) → 1× (50) → 0.5× (100).
//! `respirar` usa su propio periodo: 8 s (0) → 2 s (100), lineal.
//! Cada tira lleva un "tiempo virtual" que avanza a ese ritmo; cuando cambia la
//! velocidad se re-ancla para que el efecto siga sin saltos.
//!
//! No hace asignaciones de memoria: el cuadro se devuelve por valor.
use crate::estado::{
    Cuadro, Efecto, Estado, EstadoTira, LEDS_POR_TIRA, NIVEL_MAX_BLANCO, NIVEL_MAX_COLOR,
    NUM_TIRAS, Rgb,
};

/// Duración del desvanecido lineal al encender o apagar.
pub const DURACION_DESVANECIDO_MS: u32 = 500;
/// Nivel del desvanecido que equivale a "encendido del todo".
const NIVEL_LLENO: u32 = 1024;

const NEGRO: Rgb = [0, 0, 0];
const ROJO: Rgb = [NIVEL_MAX_COLOR, 0, 0];
const VERDE: Rgb = [0, NIVEL_MAX_COLOR, 0];
const AZUL: Rgb = [0, 0, NIVEL_MAX_COLOR];
const MAGENTA: Rgb = [NIVEL_MAX_COLOR, 0, NIVEL_MAX_COLOR];
const CIAN: Rgb = [0, NIVEL_MAX_COLOR, NIVEL_MAX_COLOR];
const AMARILLO: Rgb = [NIVEL_MAX_COLOR, NIVEL_MAX_COLOR, 0];
const BLANCO: Rgb = [NIVEL_MAX_BLANCO; 3];

/// Paleta de `color_water`, en el orden en que entran los bloques por el LED 0.
pub const PALETA_COLOR_WATER: [Rgb; 7] = [ROJO, BLANCO, MAGENTA, CIAN, AMARILLO, AZUL, VERDE];
/// Paleta de `color_energy`, en orden.
pub const PALETA_COLOR_ENERGY: [Rgb; 7] = [CIAN, ROJO, AMARILLO, BLANCO, AZUL, MAGENTA, VERDE];
/// Paleta de `color_gradual`, en orden.
pub const PALETA_COLOR_GRADUAL: [Rgb; 7] = [MAGENTA, BLANCO, ROJO, VERDE, AZUL, AMARILLO, CIAN];

/// `marquee`: un paso cada 100 ms a velocidad 50.
const PERIODO_MARQUEE_MS: u64 = 100;
/// `arcoiris`: una vuelta completa de tono cada 10 s a velocidad 50.
const VUELTA_ARCOIRIS_MS: u64 = 10_000;
/// Tono HSV en enteros: 6 sectores × 256.
const TONO_COMPLETO: u64 = 6 * 256;
/// `color_water`: largo de cada bloque.
const LARGO_BLOQUE_CW: i64 = 10;
/// `color_water`: avanza 1 LED cada 15.6 ms (en décimas de ms) a velocidad 50.
const PASO_CW_DECIMAS_MS: u64 = 156;
/// `ciclo`: duración de cada etapa a velocidad 50 (rojo, verde, azul, blanco, bajada).
const ETAPA_CICLO_MS: u64 = 5_000;
/// `autoplay`: el tono del LED 0 da una vuelta completa cada 860 ms a velocidad 50.
const VUELTA_AUTOPLAY_MS: u64 = 860;
/// `autoplay`: LEDs por vuelta de tono a lo largo de la tira (−6° por LED).
const LEDS_VUELTA_AUTOPLAY: u64 = 60;
/// `color_energy`: salta al siguiente color cada 730 ms a velocidad 50.
const PERIODO_COLOR_ENERGY_MS: u64 = 730;
/// `color_gradual`: duración de cada pulso (0 → pico → 0) a velocidad 50.
const PULSO_COLOR_GRADUAL_MS: u64 = 2_470;
/// `color_gradual`: exponente de la corrección gamma del pulso triangular.
const GAMMA_COLOR_GRADUAL: f32 = 2.4;
/// `respirar`: periodo a velocidad 50 (8 s a 0, 2 s a 100).
const PERIODO_RESPIRAR_NOMINAL_MS: u64 = 5_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FaseSirena {
    Apagado,
    MitadRoja,
    MitadAzul,
    Blanco,
}

/// Secuencia de la sirena a velocidad 50: (duración en ms, fase).
const SECUENCIA_SIRENA: [(u16, FaseSirena); 21] = {
    use FaseSirena::*;
    [
        (60, MitadRoja),
        (50, Apagado),
        (60, MitadRoja),
        (50, Apagado),
        (60, MitadRoja),
        (50, Apagado),
        (80, Apagado),
        (60, MitadAzul),
        (50, Apagado),
        (60, MitadAzul),
        (50, Apagado),
        (60, MitadAzul),
        (50, Apagado),
        (80, Apagado),
        (40, Blanco),
        (60, Apagado),
        (40, Blanco),
        (60, Apagado),
        (40, Blanco),
        (60, Apagado),
        (120, Apagado),
    ]
};

/// Duración total de una vuelta de la sirena a velocidad 50 (1240 ms).
const DURACION_SIRENA_MS: u64 = {
    let mut total = 0u64;
    let mut i = 0;
    while i < SECUENCIA_SIRENA.len() {
        total += SECUENCIA_SIRENA[i].0 as u64;
        i += 1;
    }
    total
};

/// Factor (en milésimas) que multiplica los tiempos nominales según la velocidad.
/// 0 → 4000 (4× más lento), 50 → 1000, 100 → 500 (2× más rápido); lineal por tramos.
fn factor_general(velocidad: u8) -> u32 {
    let v = u32::from(velocidad.min(100));
    if v <= 50 { 4000 - 60 * v } else { 1000 - 10 * (v - 50) }
}

/// Factor para `respirar`: periodo = 8000 − 60·v ms, relativo a los 5000 ms nominales.
fn factor_respirar(velocidad: u8) -> u32 {
    let v = u32::from(velocidad.min(100));
    (8000 - 60 * v) * 1000 / PERIODO_RESPIRAR_NOMINAL_MS as u32
}

fn factor_de(tira: &EstadoTira) -> u32 {
    match tira.efecto {
        Efecto::Respirar => factor_respirar(tira.velocidad),
        _ => factor_general(tira.velocidad),
    }
}

/// Tiempo virtual de una tira: avanza `1000 / factor_milli` ms por cada ms real.
#[derive(Clone, Copy, Debug)]
struct Reloj {
    /// 0 = sin iniciar.
    factor_milli: u32,
    t_ancla: u32,
    tv_ancla: u64,
}

impl Reloj {
    const fn new() -> Self {
        Self { factor_milli: 0, t_ancla: 0, tv_ancla: 0 }
    }

    fn tv(&self, t_ms: u32) -> u64 {
        let dt = u64::from(t_ms.wrapping_sub(self.t_ancla));
        self.tv_ancla + dt * 1000 / u64::from(self.factor_milli)
    }

    /// Devuelve el tiempo virtual en `t_ms`. Re-ancla si cambia el factor (para no
    /// saltar) o si la distancia al ancla se acerca al desborde de `u32`.
    fn avanzar(&mut self, factor_milli: u32, t_ms: u32) -> u64 {
        if self.factor_milli == 0 {
            // Primer uso: anclado en t = 0, así el efecto es función directa de t.
            self.factor_milli = factor_milli;
        } else if factor_milli != self.factor_milli
            || t_ms.wrapping_sub(self.t_ancla) >= 1 << 30
        {
            self.tv_ancla = self.tv(t_ms);
            self.t_ancla = t_ms;
            self.factor_milli = factor_milli;
        }
        self.tv(t_ms)
    }
}

/// Desvanecido lineal de encendido/apagado.
#[derive(Clone, Copy, Debug)]
struct Desvanecido {
    iniciado: bool,
    objetivo: bool,
    en_transicion: bool,
    t_cambio: u32,
    nivel_inicio: u32,
}

impl Desvanecido {
    const fn new() -> Self {
        Self { iniciado: false, objetivo: false, en_transicion: false, t_cambio: 0, nivel_inicio: 0 }
    }

    fn nivel(&self, t_ms: u32) -> u32 {
        let fin = if self.objetivo { NIVEL_LLENO } else { 0 };
        if !self.en_transicion {
            return fin;
        }
        let dt = t_ms.wrapping_sub(self.t_cambio).min(DURACION_DESVANECIDO_MS);
        let ini = self.nivel_inicio;
        if fin >= ini {
            ini + (fin - ini) * dt / DURACION_DESVANECIDO_MS
        } else {
            ini - (ini - fin) * dt / DURACION_DESVANECIDO_MS
        }
    }

    /// Nivel 0..=NIVEL_LLENO en `t_ms`. El primer cuadro no se desvanece.
    fn actualizar(&mut self, encendido: bool, t_ms: u32) -> u32 {
        if !self.iniciado {
            self.iniciado = true;
            self.objetivo = encendido;
            self.en_transicion = false;
        } else if encendido != self.objetivo {
            // Parte del nivel actual (puede estar a mitad de otro desvanecido).
            self.nivel_inicio = self.nivel(t_ms);
            self.t_cambio = t_ms;
            self.objetivo = encendido;
            self.en_transicion = true;
        } else if self.en_transicion
            && t_ms.wrapping_sub(self.t_cambio) >= DURACION_DESVANECIDO_MS
        {
            self.en_transicion = false;
        }
        self.nivel(t_ms)
    }
}

pub struct Motor {
    relojes: [Reloj; NUM_TIRAS],
    desvanecido: Desvanecido,
}

impl Motor {
    pub fn new() -> Self {
        Self { relojes: [Reloj::new(); NUM_TIRAS], desvanecido: Desvanecido::new() }
    }

    /// Calcula el cuadro para el instante `t_ms` (ms desde el arranque).
    pub fn cuadro(&mut self, estado: &Estado, t_ms: u32) -> Cuadro {
        let mut cuadro: Cuadro = [[NEGRO; LEDS_POR_TIRA]; NUM_TIRAS];
        let nivel = self.desvanecido.actualizar(estado.encendido, t_ms);

        for (idx, (tira, pixeles)) in estado.tiras.iter().zip(cuadro.iter_mut()).enumerate() {
            // El reloj avanza aunque la salida sea 0, para no saltar al volver.
            let tv = self.relojes[idx].avanzar(factor_de(tira), t_ms);
            if nivel == 0 || estado.brillo == 0 {
                continue;
            }
            dibujar(tira, idx, tv, pixeles);
            for p in pixeles.iter_mut() {
                *p = escalar(*p, estado.brillo, nivel);
            }
        }
        cuadro
    }
}

impl Default for Motor {
    fn default() -> Self {
        Self::new()
    }
}

/// Aplica brillo y nivel de desvanecido, y luego el tope por canal.
fn escalar(c: Rgb, brillo: u8, nivel: u32) -> Rgb {
    let escala = u32::from(brillo) * nivel;
    let div = 255 * NIVEL_LLENO;
    let out = c.map(|v| (u32::from(v) * escala / div) as u8);
    let tope = if out[0] == out[1] && out[1] == out[2] { NIVEL_MAX_BLANCO } else { NIVEL_MAX_COLOR };
    // Si algún canal supera el tope, se reescalan los tres en la misma proporción (conserva el tono).
    let max = u32::from(*out.iter().max().unwrap_or(&0));
    if max > u32::from(tope) {
        out.map(|v| (u32::from(v) * u32::from(tope) / max) as u8)
    } else {
        out
    }
}

/// Dibuja el efecto (antes del escalado) para la tira `idx` en el tiempo virtual `tv`.
fn dibujar(tira: &EstadoTira, idx: usize, tv: u64, px: &mut [Rgb; LEDS_POR_TIRA]) {
    match tira.efecto {
        Efecto::Solido => px.fill(tira.color),
        Efecto::Arcoiris => arcoiris(tv, px),
        Efecto::Marquee => marquee(tira.color, tv, px),
        Efecto::ColorWater => color_water(tv, px),
        Efecto::Sirena => sirena(idx, tv, px),
        Efecto::Ciclo => ciclo(tv, px),
        Efecto::Respirar => respirar(tira.color, tv, px),
        Efecto::Autoplay => autoplay(tv, px),
        Efecto::ColorEnergy => color_energy(tv, px),
        Efecto::ColorGradual => color_gradual(tv, px),
    }
}

fn arcoiris(tv: u64, px: &mut [Rgb; LEDS_POR_TIRA]) {
    let n = LEDS_POR_TIRA as u64;
    let t = tv % VUELTA_ARCOIRIS_MS;
    for (i, p) in px.iter_mut().enumerate() {
        // tono = i/n + t/vuelta (en vueltas), llevado a 0..TONO_COMPLETO
        let num = (i as u64 * VUELTA_ARCOIRIS_MS + t * n) * TONO_COMPLETO;
        let tono = (num / (n * VUELTA_ARCOIRIS_MS)) % TONO_COMPLETO;
        *p = tono_a_rgb(tono as u16);
    }
}

/// HSV con saturación y valor completos; `tono` en 0..1536.
fn tono_a_rgb(tono: u16) -> Rgb {
    let f = (tono % 256) as u8;
    match tono / 256 {
        0 => [255, f, 0],
        1 => [255 - f, 255, 0],
        2 => [0, 255, f],
        3 => [0, 255 - f, 255],
        4 => [f, 0, 255],
        _ => [255, 0, 255 - f],
    }
}

fn marquee(color: Rgb, tv: u64, px: &mut [Rgb; LEDS_POR_TIRA]) {
    let paso = tv / PERIODO_MARQUEE_MS;
    for (i, p) in px.iter_mut().enumerate() {
        *p = if (i as u64 + paso) % 2 == 0 { color } else { NEGRO };
    }
}

fn color_water(tv: u64, px: &mut [Rgb; LEDS_POR_TIRA]) {
    let n_paleta = PALETA_COLOR_WATER.len() as i64;
    let periodo = (LARGO_BLOQUE_CW * n_paleta) as u64;
    // LEDs que ha avanzado el patrón (módulo un periodo completo de la paleta).
    let avance = ((tv * 10 / PASO_CW_DECIMAS_MS) % periodo) as i64;
    for (i, p) in px.iter_mut().enumerate() {
        // Posición dentro del patrón; el bloque más nuevo es el que está en el LED 0.
        let pos = avance + (LARGO_BLOQUE_CW - 1) - i as i64;
        let bloque = pos.div_euclid(LARGO_BLOQUE_CW).rem_euclid(n_paleta);
        *p = PALETA_COLOR_WATER[bloque as usize];
    }
}

fn fase_sirena(tv: u64) -> FaseSirena {
    let mut resto = tv % DURACION_SIRENA_MS;
    for &(dur, fase) in SECUENCIA_SIRENA.iter() {
        let dur = u64::from(dur);
        if resto < dur {
            return fase;
        }
        resto -= dur;
    }
    FaseSirena::Apagado
}

fn sirena(idx: usize, tv: u64, px: &mut [Rgb; LEDS_POR_TIRA]) {
    let fase = fase_sirena(tv);
    // Tira 0: roja en la primera mitad; tira 1 en espejo.
    let roja_primero = idx % 2 == 0;
    for (i, p) in px.iter_mut().enumerate() {
        let mitad_roja = (i < LEDS_POR_TIRA / 2) == roja_primero;
        *p = match fase {
            FaseSirena::Apagado => NEGRO,
            FaseSirena::Blanco => BLANCO,
            FaseSirena::MitadRoja if mitad_roja => ROJO,
            FaseSirena::MitadAzul if !mitad_roja => AZUL,
            _ => NEGRO,
        };
    }
}

fn ciclo(tv: u64, px: &mut [Rgb; LEDS_POR_TIRA]) {
    let pos = tv % (5 * ETAPA_CICLO_MS);
    let color = match pos / ETAPA_CICLO_MS {
        0 => ROJO,
        1 => VERDE,
        2 => AZUL,
        3 => BLANCO,
        _ => {
            let resto = ETAPA_CICLO_MS - pos % ETAPA_CICLO_MS;
            let v = u64::from(NIVEL_MAX_BLANCO) * resto / ETAPA_CICLO_MS;
            [v as u8; 3]
        }
    };
    px.fill(color);
}

fn respirar(color: Rgb, tv: u64, px: &mut [Rgb; LEDS_POR_TIRA]) {
    let fase = (tv % PERIODO_RESPIRAR_NOMINAL_MS) as f32 / PERIODO_RESPIRAR_NOMINAL_MS as f32;
    let k = 0.5 - 0.5 * (core::f32::consts::TAU * fase).cos();
    let c = color.map(|v| (f32::from(v) * k + 0.5).min(255.0) as u8);
    px.fill(c);
}

/// Arcoíris de la app: tono(i) = tono0 − 6°·i (una vuelta cada 60 LEDs), con tono0
/// avanzando una vuelta cada `VUELTA_AUTOPLAY_MS`. Nivel máximo `NIVEL_MAX_COLOR`.
fn autoplay(tv: u64, px: &mut [Rgb; LEDS_POR_TIRA]) {
    let t = tv % VUELTA_AUTOPLAY_MS;
    // Tono en vueltas = t/VUELTA − i/LEDS_VUELTA; denominador común VUELTA·LEDS_VUELTA.
    let den = VUELTA_AUTOPLAY_MS * LEDS_VUELTA_AUTOPLAY;
    for (i, p) in px.iter_mut().enumerate() {
        let atraso = (i as u64 % LEDS_VUELTA_AUTOPLAY) * VUELTA_AUTOPLAY_MS;
        let num = (t * LEDS_VUELTA_AUTOPLAY + den - atraso) % den;
        let tono = num * TONO_COMPLETO / den;
        let c = tono_a_rgb(tono as u16);
        *p = c.map(|v| (u32::from(v) * u32::from(NIVEL_MAX_COLOR) / 255) as u8);
    }
}

/// Color sólido que salta al siguiente de la paleta cada `PERIODO_COLOR_ENERGY_MS`.
fn color_energy(tv: u64, px: &mut [Rgb; LEDS_POR_TIRA]) {
    let n = PALETA_COLOR_ENERGY.len() as u64;
    px.fill(PALETA_COLOR_ENERGY[((tv / PERIODO_COLOR_ENERGY_MS) % n) as usize]);
}

/// Pulso por color: nivel = pico · tri^2.4, con `tri` triangular 0 → 1 → 0 en
/// `PULSO_COLOR_GRADUAL_MS`; luego el siguiente color de la paleta.
fn color_gradual(tv: u64, px: &mut [Rgb; LEDS_POR_TIRA]) {
    let n = PALETA_COLOR_GRADUAL.len() as u64;
    let pico = PALETA_COLOR_GRADUAL[((tv / PULSO_COLOR_GRADUAL_MS) % n) as usize];
    let fase = (tv % PULSO_COLOR_GRADUAL_MS) as f32 / PULSO_COLOR_GRADUAL_MS as f32;
    let tri = 1.0 - (2.0 * fase - 1.0).abs();
    let k = tri.powf(GAMMA_COLOR_GRADUAL);
    px.fill(pico.map(|v| (f32::from(v) * k + 0.5).min(255.0) as u8));
}
