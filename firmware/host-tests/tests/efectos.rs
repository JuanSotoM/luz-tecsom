//! Tests de host del motor de efectos (docs/TAREA.md §4.2).
use luz_host_tests::efectos::{
    Motor, PALETA_COLOR_ENERGY, PALETA_COLOR_GRADUAL, PALETA_COLOR_WATER,
};
use luz_host_tests::estado::{
    Cuadro, Efecto, Estado, EstadoTira, LEDS_POR_TIRA, NIVEL_MAX_BLANCO, NIVEL_MAX_COLOR, Rgb,
};

fn estado(efecto: Efecto, color: Rgb, velocidad: u8, brillo: u8) -> Estado {
    let tira = EstadoTira { efecto, color, velocidad };
    Estado { encendido: true, brillo, tiras: [tira.clone(), tira] }
}

fn todo_cero(c: &Cuadro) -> bool {
    c.iter().flatten().all(|p| *p == [0, 0, 0])
}

fn max_canal(c: &Cuadro) -> u8 {
    c.iter().flatten().flatten().copied().max().unwrap()
}

#[test]
fn tope_de_nivel_color_y_blanco() {
    let mut m = Motor::new();
    let c = m.cuadro(&estado(Efecto::Solido, [255, 0, 0], 50, 255), 0);
    assert!(c.iter().flatten().all(|p| *p == [NIVEL_MAX_COLOR, 0, 0]));

    let mut m = Motor::new();
    let c = m.cuadro(&estado(Efecto::Solido, [255, 255, 255], 50, 255), 0);
    assert!(c.iter().flatten().all(|p| *p == [NIVEL_MAX_BLANCO; 3]));

    let mut m = Motor::new();
    let c = m.cuadro(&estado(Efecto::Solido, [255, 255, 0], 50, 255), 0);
    assert!(c.iter().flatten().all(|p| *p == [0xD5, 0xD5, 0]));
}

#[test]
fn tope_en_todos_los_efectos() {
    for efecto in Efecto::TODOS {
        let mut m = Motor::new();
        let e = estado(efecto, [255, 255, 255], 50, 255);
        for t in (0..30_000).step_by(37) {
            let c = m.cuadro(&e, t);
            for p in c.iter().flatten() {
                assert!(p.iter().all(|&v| v <= NIVEL_MAX_COLOR), "{efecto:?} t={t} {p:?}");
                if p[0] == p[1] && p[1] == p[2] {
                    assert!(p[0] <= NIVEL_MAX_BLANCO, "{efecto:?} t={t} {p:?}");
                }
            }
        }
    }
}

#[test]
fn brillo_escala_el_canal() {
    let mut m = Motor::new();
    let c = m.cuadro(&estado(Efecto::Solido, [200, 100, 0], 50, 128), 0);
    assert_eq!(c[0][0], [(200 * 128 / 255) as u8, (100 * 128 / 255) as u8, 0]);
}

#[test]
fn brillo_cero_todo_cero() {
    for efecto in Efecto::TODOS {
        let mut m = Motor::new();
        let e = estado(efecto, [255, 128, 64], 50, 0);
        for t in (0..10_000).step_by(20) {
            assert!(todo_cero(&m.cuadro(&e, t)), "{efecto:?} t={t}");
        }
    }
}

#[test]
fn marquee_alterna_cada_100_ms() {
    let mut m = Motor::new();
    let e = estado(Efecto::Marquee, [200, 0, 0], 50, 255);
    let a = m.cuadro(&e, 0);
    let b = m.cuadro(&e, 100);
    for i in 0..LEDS_POR_TIRA {
        let encendido_a = i % 2 == 0;
        assert_eq!(a[0][i] != [0, 0, 0], encendido_a, "t=0 LED {i}");
        assert_eq!(b[0][i] != [0, 0, 0], !encendido_a, "t=100 LED {i}");
    }
    // Todavía no cambia a los 99 ms.
    assert_eq!(m.cuadro(&e, 99), a);
}

#[test]
fn marquee_escala_con_la_velocidad() {
    // Velocidad 100: paso cada 50 ms.
    let mut m = Motor::new();
    let e = estado(Efecto::Marquee, [200, 0, 0], 100, 255);
    let a = m.cuadro(&e, 0);
    assert_eq!(m.cuadro(&e, 49), a);
    assert_ne!(m.cuadro(&e, 50), a);

    // Velocidad 0: paso cada 400 ms.
    let mut m = Motor::new();
    let e = estado(Efecto::Marquee, [200, 0, 0], 0, 255);
    let a = m.cuadro(&e, 0);
    assert_eq!(m.cuadro(&e, 399), a);
    assert_ne!(m.cuadro(&e, 400), a);
}

#[test]
fn cambio_de_velocidad_sin_salto() {
    let mut m = Motor::new();
    let lento = estado(Efecto::Marquee, [200, 0, 0], 50, 255);
    let rapido = estado(Efecto::Marquee, [200, 0, 0], 100, 255);
    let antes = m.cuadro(&lento, 1_030); // paso 10
    // Al cambiar la velocidad el patrón sigue donde estaba...
    assert_eq!(m.cuadro(&rapido, 1_030), antes);
    // ...y avanza al nuevo ritmo desde ahí: faltaban 70 ms virtuales para el
    // paso 11, que a velocidad 100 son 35 ms reales.
    assert_eq!(m.cuadro(&rapido, 1_064), antes);
    assert_ne!(m.cuadro(&rapido, 1_065), antes);
}

#[test]
fn color_water_bloques_de_10() {
    let mut m = Motor::new();
    let e = estado(Efecto::ColorWater, [0, 0, 0], 50, 255);
    let c = m.cuadro(&e, 0);
    for tira in c.iter() {
        for bloque in tira.chunks(10) {
            assert!(bloque.iter().all(|p| *p == bloque[0]), "{bloque:?}");
        }
        assert_ne!(tira[0], tira[10]);
        assert_ne!(tira[10], tira[20]);
        assert_eq!(tira[0], PALETA_COLOR_WATER[0]);
    }
}

#[test]
fn color_water_entra_por_el_led_0() {
    let mut m = Motor::new();
    let e = estado(Efecto::ColorWater, [0, 0, 0], 50, 255);
    let c0 = m.cuadro(&e, 0);
    // ~15.6 ms después el patrón avanzó 1 LED: entra un color nuevo por el LED 0.
    let c1 = m.cuadro(&e, 16);
    assert_eq!(c1[0][0], PALETA_COLOR_WATER[1]);
    assert_eq!(&c1[0][1..], &c0[0][..LEDS_POR_TIRA - 1]);
    // A los 156 ms avanzó 10 LEDs: bloques alineados otra vez, desplazados un bloque.
    let c10 = m.cuadro(&e, 156);
    assert_eq!(&c10[0][10..], &c0[0][..20]);
    assert!(c10[0][..10].iter().all(|p| *p == PALETA_COLOR_WATER[1]));
    // El blanco de la paleta usa NIVEL_MAX_BLANCO.
    assert_eq!(PALETA_COLOR_WATER[1], [NIVEL_MAX_BLANCO; 3]);
}

#[test]
fn sirena_primer_destello_mitades_correctas() {
    let mut m = Motor::new();
    let e = estado(Efecto::Sirena, [0, 0, 0], 50, 255);
    let rojo = [NIVEL_MAX_COLOR, 0, 0];
    let azul = [0, 0, NIVEL_MAX_COLOR];

    let c = m.cuadro(&e, 10);
    for i in 0..LEDS_POR_TIRA {
        let (t0, t1) = if i < 15 { (rojo, [0, 0, 0]) } else { ([0, 0, 0], rojo) };
        assert_eq!(c[0][i], t0, "tira 0 LED {i}");
        assert_eq!(c[1][i], t1, "tira 1 LED {i}");
    }
    // Apagado entre destellos (60..110 ms).
    assert!(todo_cero(&m.cuadro(&e, 80)));
    // Primer destello azul: 3×110 + 80 = 410 ms.
    let c = m.cuadro(&e, 420);
    for i in 0..LEDS_POR_TIRA {
        let (t0, t1) = if i < 15 { ([0, 0, 0], azul) } else { (azul, [0, 0, 0]) };
        assert_eq!(c[0][i], t0, "tira 0 LED {i}");
        assert_eq!(c[1][i], t1, "tira 1 LED {i}");
    }
    // Primer destello blanco: 410 + 330 + 80 = 820 ms, toda la tira.
    let c = m.cuadro(&e, 830);
    assert!(c.iter().flatten().all(|p| *p == [NIVEL_MAX_BLANCO; 3]));
    // La secuencia dura 1240 ms y repite.
    assert_eq!(m.cuadro(&e, 1_250), m.cuadro(&e, 10));
}

#[test]
fn ciclo_rojo_verde_azul_blanco_y_bajada() {
    let mut m = Motor::new();
    let e = estado(Efecto::Ciclo, [0, 0, 0], 50, 255);
    assert_eq!(m.cuadro(&e, 0)[0][0], [NIVEL_MAX_COLOR, 0, 0]);
    assert_eq!(m.cuadro(&e, 5_000)[0][0], [0, NIVEL_MAX_COLOR, 0]);
    assert_eq!(m.cuadro(&e, 10_000)[0][0], [0, 0, NIVEL_MAX_COLOR]);
    assert_eq!(m.cuadro(&e, 15_000)[0][0], [NIVEL_MAX_BLANCO; 3]);
    let medio = m.cuadro(&e, 22_500)[0][0];
    assert_eq!(medio, [NIVEL_MAX_BLANCO / 2; 3]);
    assert_eq!(m.cuadro(&e, 25_000)[0][0], [NIVEL_MAX_COLOR, 0, 0]);
}

#[test]
fn respirar_minimo_y_maximo() {
    let mut m = Motor::new();
    let e = estado(Efecto::Respirar, [200, 100, 0], 50, 255);
    assert!(todo_cero(&m.cuadro(&e, 0)));
    assert_eq!(m.cuadro(&e, 2_500)[0][0], [200, 100, 0]); // T = 5 s a velocidad 50
    let mut m = Motor::new();
    let e = estado(Efecto::Respirar, [200, 100, 0], 100, 255);
    assert_eq!(m.cuadro(&e, 1_000)[0][0], [200, 100, 0]); // T = 2 s a velocidad 100
}

#[test]
fn arcoiris_recorre_un_ciclo_en_la_tira_y_da_la_vuelta_en_10_s() {
    let mut m = Motor::new();
    let e = estado(Efecto::Arcoiris, [0, 0, 0], 50, 255);
    let c = m.cuadro(&e, 0);
    assert_eq!(c[0][0], [NIVEL_MAX_COLOR, 0, 0]); // tono 0, con tope
    assert_eq!(c[0][10], [0, NIVEL_MAX_COLOR, 0]); // 1/3 de vuelta: verde
    assert_eq!(c[0][20], [0, 0, NIVEL_MAX_COLOR]); // 2/3 de vuelta: azul
    // Desplazado 1/3 de vuelta a los 10/3 s; la vuelta completa a los 10 s.
    let c3 = m.cuadro(&e, 10_000 / 3 + 1);
    assert_eq!(c3[0][0], c[0][10]);
    assert_eq!(m.cuadro(&e, 10_000), c);
}

#[test]
fn apagado_todo_cero_tras_desvanecido() {
    let mut m = Motor::new();
    let mut e = estado(Efecto::Solido, [200, 200, 0], 50, 255);
    let lleno = m.cuadro(&e, 0);
    assert_eq!(lleno[0][0], [200, 200, 0]);

    e.encendido = false;
    let _ = m.cuadro(&e, 1_000);
    let medio = m.cuadro(&e, 1_250)[0][0];
    assert!(medio[0] > 0 && medio[0] < 200, "{medio:?}");
    assert!(todo_cero(&m.cuadro(&e, 1_600)));
    assert!(todo_cero(&m.cuadro(&e, 5_000)));

    // Al volver a encender, sube en ~500 ms.
    e.encendido = true;
    assert!(todo_cero(&m.cuadro(&e, 6_000)));
    let medio = m.cuadro(&e, 6_250)[0][0];
    assert!(medio[0] > 0 && medio[0] < 200, "{medio:?}");
    assert_eq!(m.cuadro(&e, 6_600), lleno);
}

#[test]
fn las_tiras_usan_su_propio_estado() {
    let mut m = Motor::new();
    let mut e = estado(Efecto::Solido, [200, 0, 0], 50, 255);
    e.tiras[1] = EstadoTira { efecto: Efecto::Solido, color: [0, 0, 100], velocidad: 50 };
    let c = m.cuadro(&e, 0);
    assert!(c[0].iter().all(|p| *p == [200, 0, 0]));
    assert!(c[1].iter().all(|p| *p == [0, 0, 100]));
    assert!(max_canal(&c) <= NIVEL_MAX_COLOR);
}

#[test]
fn estado_desde_json_de_la_api() {
    // El estado llega por la API web en JSON; el motor lo usa tal cual.
    let json = r#"{"encendido":true,"brillo":255,"tiras":[
        {"efecto":"color_water","color":[0,0,0],"velocidad":50},
        {"efecto":"sirena","color":[0,0,0],"velocidad":50}]}"#;
    let e: Estado = serde_json::from_str(json).unwrap();
    let c = Motor::new().cuadro(&e, 0);
    assert_eq!(c[0][0], PALETA_COLOR_WATER[0]);
    assert_eq!(c[1][29], [NIVEL_MAX_COLOR, 0, 0]);
    assert_eq!(c[1][0], [0, 0, 0]);
}

/// Tono HSV en grados (0..360) de un color.
fn tono_grados(p: Rgb) -> f32 {
    let [r, g, b] = p.map(f32::from);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    assert!(d > 0.0, "color sin tono: {p:?}");
    let h = if max == r {
        60.0 * ((g - b) / d)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    h.rem_euclid(360.0)
}

/// Diferencia de tono `a − b` llevada a (−180, 180].
fn dif_tono(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    if d > 180.0 { d - 360.0 } else { d }
}

#[test]
fn color_energy_salta_cada_730_ms_en_orden() {
    let mut m = Motor::new();
    let e = estado(Efecto::ColorEnergy, [0, 0, 0], 50, 255);
    for (k, color) in PALETA_COLOR_ENERGY.iter().enumerate() {
        let t0 = k as u32 * 730;
        for t in [t0, t0 + 1, t0 + 365, t0 + 729] {
            let c = m.cuadro(&e, t);
            assert!(c.iter().flatten().all(|p| p == color), "k={k} t={t} {:?}", c[0][0]);
        }
    }
    // Repite la paleta.
    assert_eq!(m.cuadro(&e, 7 * 730)[0][0], PALETA_COLOR_ENERGY[0]);
    // Orden medido: cian, rojo, amarillo, blanco, azul, magenta, verde.
    let (c, w) = (NIVEL_MAX_COLOR, NIVEL_MAX_BLANCO);
    assert_eq!(
        PALETA_COLOR_ENERGY,
        [[0, c, c], [c, 0, 0], [c, c, 0], [w, w, w], [0, 0, c], [c, 0, c], [0, c, 0]]
    );
    // A velocidad 100 salta cada 365 ms.
    let mut m = Motor::new();
    let e = estado(Efecto::ColorEnergy, [0, 0, 0], 100, 255);
    assert_eq!(m.cuadro(&e, 364)[0][0], PALETA_COLOR_ENERGY[0]);
    assert_eq!(m.cuadro(&e, 365)[0][0], PALETA_COLOR_ENERGY[1]);
}

#[test]
fn color_gradual_pulso_por_color() {
    let mut m = Motor::new();
    let e = estado(Efecto::ColorGradual, [0, 0, 0], 50, 255);
    for (k, pico) in PALETA_COLOR_GRADUAL.iter().enumerate() {
        let t0 = k as u32 * 2_470;
        // Cerca de 0 al inicio del pulso.
        let ini = m.cuadro(&e, t0 + 10)[0][0];
        assert!(ini.iter().all(|&v| v <= 1), "k={k} {ini:?}");
        // Pico a la mitad del pulso, en toda la tira.
        let c = m.cuadro(&e, t0 + 1_235);
        assert!(c.iter().flatten().all(|p| p == pico), "k={k} {:?}", c[0][0]);
        // Sube de forma monótona hasta el pico.
        let a = m.cuadro(&e, t0 + 400)[0][0];
        let b = m.cuadro(&e, t0 + 800)[0][0];
        let canal = pico.iter().position(|&v| v > 0).unwrap();
        assert!(a[canal] < b[canal] && b[canal] < pico[canal], "k={k} {a:?} {b:?}");
        // Simétrico al bajar.
        assert_eq!(m.cuadro(&e, t0 + 2_470 - 800)[0][0], b);
        // Casi apagado al final.
        let fin = m.cuadro(&e, t0 + 2_465)[0][0];
        assert!(fin.iter().all(|&v| v <= 1), "k={k} {fin:?}");
    }
    // Orden medido: magenta, blanco, rojo, verde, azul, amarillo, cian.
    let (c, w) = (NIVEL_MAX_COLOR, NIVEL_MAX_BLANCO);
    assert_eq!(
        PALETA_COLOR_GRADUAL,
        [[c, 0, c], [w, w, w], [c, 0, 0], [0, c, 0], [0, 0, c], [c, c, 0], [0, c, c]]
    );
    // Forma tri^2.4: a 1/4 del pulso (tri = 0.5) el nivel es pico · 0.5^2.4 ≈ 0.19.
    let cuarto = m.cuadro(&e, 2_470 / 4)[0][0][0];
    let esperado = f32::from(NIVEL_MAX_COLOR) * 0.5f32.powf(2.4);
    assert!((f32::from(cuarto) - esperado).abs() <= 2.0, "{cuarto} vs {esperado}");
}

#[test]
fn autoplay_6_grados_por_led_y_avanza() {
    let mut m = Motor::new();
    let e = estado(Efecto::Autoplay, [0, 0, 0], 50, 255);
    let c = m.cuadro(&e, 123);
    for tira in c.iter() {
        for i in 1..LEDS_POR_TIRA {
            let d = dif_tono(tono_grados(tira[i]), tono_grados(tira[i - 1]));
            assert!((d + 6.0).abs() <= 1.0, "LED {i}: {d}");
            // Saturación completa y nivel máximo NIVEL_MAX_COLOR.
            assert_eq!(*tira[i].iter().min().unwrap(), 0, "LED {i} {:?}", tira[i]);
            assert_eq!(*tira[i].iter().max().unwrap(), NIVEL_MAX_COLOR, "LED {i}");
        }
    }
    // Avanza: a los 860/12 ms el tono del LED 0 subió ~30°.
    let t0 = tono_grados(m.cuadro(&e, 0)[0][0]);
    let t1 = tono_grados(m.cuadro(&e, 860 / 12)[0][0]);
    let d = dif_tono(t1, t0);
    assert!((d - 30.0).abs() <= 1.0, "{d}");
    // Vuelta completa en 860 ms.
    assert_eq!(m.cuadro(&e, 860), m.cuadro(&e, 0));
    // Las dos tiras usan la misma fórmula.
    let c = m.cuadro(&e, 500);
    assert_eq!(c[0], c[1]);
}

#[test]
fn tope_en_efectos_nuevos_durante_30_s() {
    for efecto in [Efecto::Autoplay, Efecto::ColorEnergy, Efecto::ColorGradual] {
        for velocidad in [0, 50, 100] {
            let mut m = Motor::new();
            let e = estado(efecto, [255, 255, 255], velocidad, 255);
            for t in (0..30_000).step_by(7) {
                for p in m.cuadro(&e, t).iter().flatten() {
                    assert!(p.iter().all(|&v| v <= NIVEL_MAX_COLOR), "{efecto:?} t={t} {p:?}");
                    if p[0] == p[1] && p[1] == p[2] {
                        assert!(p[0] <= NIVEL_MAX_BLANCO, "{efecto:?} t={t} {p:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn efectos_nuevos_en_json() {
    for (nombre, efecto) in [
        ("autoplay", Efecto::Autoplay),
        ("color_energy", Efecto::ColorEnergy),
        ("color_gradual", Efecto::ColorGradual),
    ] {
        assert_eq!(serde_json::to_string(&efecto).unwrap(), format!("\"{nombre}\""));
        assert!(Efecto::TODOS.contains(&efecto));
    }
}
