//! Performance probes over the design scenes: CPU per frame, idle repaints,
//! and a large synthetic library. Ignored by default; run alone, in
//! release, with the same scratch environment as the screenshots:
//!
//! ```sh
//! cargo test --release -p tonepush-gui --lib screenshots::probe -- --ignored --test-threads=1 --nocapture
//! ```

use std::time::{Duration, Instant};

use egui_kittest::Harness;

use super::{Demo, Scene};
use crate::{theme, App};

/// This thread's time on a CPU, in nanoseconds: what a frame cost it,
/// leaving out the time other work on the machine took the core.
#[cfg(unix)]
fn cpu_ns() -> u64 {
    #[repr(C)]
    struct Timespec {
        seconds: i64,
        nanoseconds: i64,
    }
    unsafe extern "C" {
        fn clock_gettime(clock: i32, time: *mut Timespec) -> i32;
    }
    #[cfg(target_vendor = "apple")]
    const CLOCK_THREAD_CPUTIME_ID: i32 = 16;
    #[cfg(not(target_vendor = "apple"))]
    const CLOCK_THREAD_CPUTIME_ID: i32 = 3;
    let mut time = Timespec {
        seconds: 0,
        nanoseconds: 0,
    };
    // SAFETY: a valid clock id and a pointer to a live timespec.
    unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &mut time) };
    time.seconds as u64 * 1_000_000_000 + time.nanoseconds as u64
}

/// Windows has no thread clock to link against here, so the probes there
/// time frames by the wall clock, which counts what else ran on the core.
#[cfg(not(unix))]
fn cpu_ns() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

/// Resident memory of the process, in KiB.
fn rss_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find(|line| line.starts_with("VmRSS:"))?
                .split_whitespace()
                .nth(1)?
                .parse()
                .ok()
        })
        .unwrap_or(0)
}

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

fn scratch_env() {
    for variable in ["TONEPUSH_LIBRARY", "TONEPUSH_BACKUPS", "TONEPUSH_CONFIG"] {
        assert!(std::env::var_os(variable).is_some(), "set {variable}");
    }
}

fn appearances() -> Vec<theme::Appearance> {
    env_or("PROBE_THEMES", "dark,light")
        .split(',')
        .filter_map(|name| match name.trim() {
            "dark" => Some(theme::Appearance::Dark),
            "light" => Some(theme::Appearance::Light),
            _ => None,
        })
        .collect()
}

fn harness(scene: Scene, appearance: theme::Appearance) -> Harness<'static, Demo> {
    Harness::builder()
        .with_size(egui::vec2(1280.0, 760.0))
        .with_pixels_per_point(1.0)
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(
            |ui, demo: &mut Demo| demo.frame(ui),
            Demo {
                scene,
                appearance,
                app: None,
                frames: 0,
            },
        )
}

/// Median, 95th percentile and maximum of `values`, in microseconds.
fn stats(values: &mut [f64]) -> (f64, f64, f64) {
    values.sort_by(f64::total_cmp);
    let at = |q: f64| values[((values.len() as f64 * q) as usize).min(values.len() - 1)];
    (at(0.5), at(0.95), values[values.len() - 1])
}

/// Steps `frames` frames, answering each one's CPU and wall time in µs.
fn measure(harness: &mut Harness<'_, Demo>, frames: usize) -> (Vec<f64>, Vec<f64>) {
    let mut cpu = Vec::with_capacity(frames);
    let mut wall = Vec::with_capacity(frames);
    for _ in 0..frames {
        let (c, w) = (cpu_ns(), Instant::now());
        harness.step();
        cpu.push((cpu_ns() - c) as f64 / 1e3);
        wall.push(w.elapsed().as_secs_f64() * 1e6);
    }
    (cpu, wall)
}

fn report(label: &str, cpu: &mut [f64], wall: &mut [f64]) {
    let (cm, c95, cmax) = stats(cpu);
    let (wm, w95, _) = stats(wall);
    eprintln!(
        "PROBE {label}: cpu median {cm:.0}us p95 {c95:.0}us max {cmax:.0}us | wall median {wm:.0}us p95 {w95:.0}us"
    );
}

/// What the last frame drew: its shapes, counted through nested ones, the
/// vertices and indices they tessellate to, and that tessellation's CPU.
fn geometry(harness: &Harness<'_, Demo>) -> (usize, usize, usize, f64) {
    let output = harness.output();
    let mut shapes = 0;
    let mut stack: Vec<&egui::Shape> = output.shapes.iter().map(|clipped| &clipped.shape).collect();
    while let Some(shape) = stack.pop() {
        match shape {
            egui::Shape::Vec(inner) => stack.extend(inner),
            _ => shapes += 1,
        }
    }
    let c = cpu_ns();
    let primitives = harness
        .ctx
        .tessellate(output.shapes.clone(), output.pixels_per_point);
    let tessellate = (cpu_ns() - c) as f64 / 1e3;
    let (mut vertices, mut indices) = (0, 0);
    for primitive in &primitives {
        if let egui::epaint::Primitive::Mesh(mesh) = &primitive.primitive {
            vertices += mesh.vertices.len();
            indices += mesh.indices.len();
        }
    }
    (shapes, vertices, indices, tessellate)
}

#[test]
#[ignore = "measures frame times; run alone in release"]
fn frames() {
    scratch_env();
    let frames: usize = env_or("PROBE_FRAMES", "400").parse().unwrap_or(400);
    let names = env_or(
        "PROBE_SCENES",
        "settings,hx-library,hx-menu-tone,hx-pedal-settings,pro-settings,hx-edit,hx-drag-tone-to-slot,hx-drag-several",
    );
    for name in names.split(',') {
        let scene = Scene::ALL
            .into_iter()
            .find(|scene| scene.name() == name.trim())
            .expect("a scene");
        for appearance in appearances() {
            let mut harness = harness(scene, appearance);
            for _ in 0..30 {
                harness.step();
            }
            let (mut cpu, mut wall) = measure(&mut harness, frames);
            let theme_name = appearance.label().to_ascii_lowercase();
            report(&format!("frame {name} {theme_name}"), &mut cpu, &mut wall);
            let (shapes, vertices, indices, tessellate) = geometry(&harness);
            eprintln!(
                "PROBE geometry {name} {theme_name}: {shapes} shapes, {vertices} vertices, {indices} indices, tessellate {tessellate:.0}us"
            );
            // Idle: two seconds of frames with no input.
            let mut causes = std::collections::BTreeMap::<String, usize>::new();
            let mut immediate = 0;
            for _ in 0..120 {
                harness.step();
                let delay = harness
                    .output()
                    .viewport_output
                    .get(&egui::ViewportId::ROOT)
                    .map_or(Duration::MAX, |viewport| viewport.repaint_delay);
                immediate += usize::from(delay.is_zero());
                for cause in harness.ctx.repaint_causes() {
                    *causes
                        .entry(format!("{}:{} {}", cause.file, cause.line, cause.reason))
                        .or_default() += 1;
                }
            }
            eprintln!("PROBE idle {name} {theme_name}: immediate {immediate} of 120");
            for (cause, count) in causes {
                eprintln!("PROBE idle-cause {name} {theme_name}: {count}x {cause}");
            }
        }
    }
}

/// A distinct synthetic preset per tone: the generated fixtures, with the
/// first snapshot named after the tone so every document hashes apart.
fn synthetic_tone(i: usize) -> Vec<u8> {
    const FIXTURES: [&[u8]; 4] = [
        include_bytes!("../../../hx-proto/tests/fixtures/gen-03-amp-cab.hxpreset"),
        include_bytes!("../../../hx-proto/tests/fixtures/gen-04-full-rig.hxpreset"),
        include_bytes!("../../../hx-proto/tests/fixtures/gen-05-effects-only.hxpreset"),
        include_bytes!("../../../hx-proto/tests/fixtures/gen-08-snapshots.hxpreset"),
    ];
    let mut preset =
        hx_proto::preset::Preset::parse(FIXTURES[i % FIXTURES.len()]).expect("a fixture parses");
    assert!(
        preset.set_snapshot_name(0, &format!("Probe {i}")),
        "fixture {} takes a snapshot name",
        i % FIXTURES.len()
    );
    preset.encode()
}

#[test]
#[ignore = "fills a scratch library; run alone in release"]
fn library() {
    scratch_env();
    let tones: usize = env_or("PROBE_TONES", "2000").parse().unwrap_or(2000);
    let frames: usize = env_or("PROBE_FRAMES", "200").parse().unwrap_or(200);
    let started = Instant::now();
    let held = crate::library::entries().len();
    for i in held..tones {
        let bytes = synthetic_tone(i);
        crate::library::keep(&format!("Probe tone {i:05}"), "hxpreset", &bytes)
            .expect("the scratch library keeps a synthetic tone");
    }
    eprintln!(
        "PROBE library filled: {} tones ({held} already there) in {:.1}s",
        crate::library::entries().len(),
        started.elapsed().as_secs_f64()
    );

    // The portable copies, which a worker writes off the UI thread, timed
    // apart and written first, so App::new below is what is left on it.
    if let Ok(catalog) = hx_catalog::Catalog::load() {
        let (c, w) = (cpu_ns(), Instant::now());
        let done = crate::write_portable(&catalog);
        eprintln!(
            "PROBE library portable copies, off the UI thread: cpu {:.1}ms wall {:.1}ms, {} written",
            (cpu_ns() - c) as f64 / 1e6,
            w.elapsed().as_secs_f64() * 1e3,
            done.written
        );
    }

    let rss_before = rss_kib();
    // The app as it starts: the window's context, channels that lead
    // nowhere, and App::new reading the library and HX Edit's catalog.
    let ctx = egui::Context::default();
    let (to_device, _nowhere) = std::sync::mpsc::channel();
    let (_silent, from_device) = std::sync::mpsc::channel();
    let (c, w) = (cpu_ns(), Instant::now());
    let mut app = App::new(&ctx, to_device, from_device);
    eprintln!(
        "PROBE library App::new: cpu {:.1}ms wall {:.1}ms, {} rows, rss +{} KiB",
        (cpu_ns() - c) as f64 / 1e6,
        w.elapsed().as_secs_f64() * 1e3,
        app.lib_entries.len(),
        rss_kib().saturating_sub(rss_before)
    );
    let mut refresh = Vec::new();
    for _ in 0..5 {
        let c = cpu_ns();
        app.refresh_library();
        refresh.push((cpu_ns() - c) as f64 / 1e3);
    }
    let (rm, _, rmax) = stats(&mut refresh);
    eprintln!(
        "PROBE library refresh_library: cpu median {:.1}ms max {:.1}ms",
        rm / 1e3,
        rmax / 1e3
    );
    drop(app);
    // Started again, as the next launch is: every tone now has its portable
    // copy, written by the first start.
    let (to_device, _nowhere) = std::sync::mpsc::channel();
    let (_silent, from_device) = std::sync::mpsc::channel();
    let (c, w) = (cpu_ns(), Instant::now());
    let app = App::new(&ctx, to_device, from_device);
    eprintln!(
        "PROBE library App::new again: cpu {:.1}ms wall {:.1}ms, {} rows",
        (cpu_ns() - c) as f64 / 1e6,
        w.elapsed().as_secs_f64() * 1e3,
        app.lib_entries.len()
    );
    drop(app);

    for appearance in appearances() {
        let theme_name = appearance.label().to_ascii_lowercase();
        let mut harness = harness(Scene::HxLibrary, appearance);
        // App::new and the scene's staging, then the whole library in place
        // of the scene's nineteen tones.
        let (c, w) = (cpu_ns(), Instant::now());
        harness.step();
        harness.step();
        let first = ((cpu_ns() - c) as f64 / 1e6, w.elapsed().as_secs_f64() * 1e3);
        harness
            .state_mut()
            .app
            .as_mut()
            .expect("staged")
            .refresh_library();
        let rows = harness
            .state()
            .app
            .as_ref()
            .map_or(0, |app| app.lib_entries.len());
        for _ in 0..20 {
            harness.step();
        }
        let (mut cpu, mut wall) = measure(&mut harness, frames);
        eprintln!(
            "PROBE library first frames {theme_name}: cpu {:.1}ms wall {:.1}ms; {rows} rows; rss {} MiB",
            first.0,
            first.1,
            rss_kib() / 1024
        );
        report(&format!("library frame {theme_name}"), &mut cpu, &mut wall);
        // A search typed: every row is matched against it each frame.
        harness
            .state_mut()
            .app
            .as_mut()
            .expect("staged")
            .library_search = "probe tone 01".to_owned();
        for _ in 0..20 {
            harness.step();
        }
        let (mut cpu, mut wall) = measure(&mut harness, frames);
        report(
            &format!("library searching frame {theme_name}"),
            &mut cpu,
            &mut wall,
        );
    }
    eprintln!("PROBE library rss end {} MiB", rss_kib() / 1024);
}

/// Frames a busy scene asks for on its own: two seconds of a window at
/// 60 Hz that draws only when the last frame asked, counted as eframe would
/// wake, with what each woken frame costs.
#[test]
#[ignore = "measures frame times; run alone in release"]
fn busy() {
    scratch_env();
    let names = env_or(
        "PROBE_SCENES",
        "hx-connect-backup,pro-connect-check,pro-firmware-writing,pro-firmware-restart",
    );
    let dt = 1.0 / 60.0;
    for name in names.split(',') {
        let scene = Scene::ALL
            .into_iter()
            .find(|scene| scene.name() == name.trim())
            .expect("a scene");
        for appearance in appearances() {
            let mut harness = harness(scene, appearance);
            for _ in 0..30 {
                harness.step();
            }
            let theme_name = appearance.label().to_ascii_lowercase();
            let (mut woken, mut cpu) = (0usize, Vec::new());
            let mut next = 0.0f64;
            for step in 0..120 {
                let now = f64::from(step) * dt;
                let start = cpu_ns();
                harness.step();
                let spent = (cpu_ns() - start) as f64 / 1000.0;
                if now + 1e-9 < next {
                    continue;
                }
                let delay = harness
                    .output()
                    .viewport_output
                    .get(&egui::ViewportId::ROOT)
                    .map_or(Duration::MAX, |viewport| viewport.repaint_delay);
                woken += 1;
                cpu.push(spent);
                next = if delay == Duration::MAX {
                    f64::INFINITY
                } else {
                    now + delay.as_secs_f64().max(dt)
                };
            }
            let (median, p95, _) = stats(&mut cpu);
            eprintln!(
                "PROBE busy {name} {theme_name}: {:.1} frames a second, cpu median {median:.0}us p95 {p95:.0}us",
                woken as f64 / (120.0 * dt)
            );
        }
    }
}
