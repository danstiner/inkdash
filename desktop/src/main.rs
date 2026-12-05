//! Spike, desktop half: run the pipeline and write what the panel would show as PNGs.

use image::{GrayImage, Rgb, RgbImage};
use inkcore::*;
use std::time::{Duration, Instant};

use inkcore::experiment::Controller;

/// The panel as the simulator sees it: one level (0..=15) per pixel.
struct Panel(Vec<u8>);

impl Panel {
    fn apply(&mut self, u: &Update) {
        for row in 0..u.rect.h {
            let d = (u.rect.y + row) * WIDTH + u.rect.x;
            self.0[d..d + u.rect.w].copy_from_slice(&u.pixels[row * u.rect.w..][..u.rect.w]);
        }
    }
    fn save(&self, path: &str) {
        GrayImage::from_fn(WIDTH as u32, HEIGHT as u32, |x, y| {
            image::Luma([self.0[y as usize * WIDTH + x as usize] * 17])
        })
        .save(path)
        .unwrap();
    }
    /// The panel with each update outlined: green for fast, red for grey.
    fn save_marked(&self, path: &str, updates: &[Update]) {
        let mut img = RgbImage::from_fn(WIDTH as u32, HEIGHT as u32, |x, y| {
            let v = self.0[y as usize * WIDTH + x as usize] * 17;
            Rgb([v, v, v])
        });
        for u in updates {
            let c = match u.waveform {
                Waveform::Fast => Rgb([0, 170, 0]),
                Waveform::Grey => Rgb([220, 0, 0]),
            };
            let r = u.rect;
            for t in 0..4 {
                for x in r.x..r.right() {
                    img.put_pixel(x as u32, (r.y + t).min(HEIGHT - 1) as u32, c);
                    img.put_pixel(x as u32, (r.bottom() - 1).saturating_sub(t) as u32, c);
                }
                for y in r.y..r.bottom() {
                    img.put_pixel((r.x + t).min(WIDTH - 1) as u32, y as u32, c);
                    img.put_pixel((r.right() - 1).saturating_sub(t) as u32, y as u32, c);
                }
            }
        }
        img.save(path).unwrap();
    }
}

/// The controller, for the experiment: image memory, the panel, and the measured costs
/// of each operation on the E1003 (SPI at 10 MHz, about 2 ms per command word).
struct Model {
    memory: Vec<u8>,
    panel: Panel,
    clock: Duration,
    busy_until: Duration,
    fast: bool,
}

impl Model {
    fn region(&self, r: Rect) -> Vec<u8> {
        (r.y..r.bottom()).flat_map(|y| self.panel.0[y * WIDTH + r.x..][..r.w].iter().copied()).collect()
    }
}

impl Controller for Model {
    type Error = std::convert::Infallible;
    fn now(&self) -> Duration {
        self.clock
    }
    fn busy(&mut self) -> bool {
        self.clock < self.busy_until
    }
    fn load(&mut self, r: Rect, px: &[u8]) -> Result<(), Self::Error> {
        for row in 0..r.h {
            let d = (r.y + row) * WIDTH + r.x;
            self.memory[d..d + r.w].copy_from_slice(&px[row * r.w..][..r.w]);
        }
        // Image address and area: 13 words; then 4 bits a pixel at 10 MHz.
        self.clock += Duration::from_millis(26) + Duration::from_secs_f64((r.w * r.h) as f64 * 4.0 / 10e6);
        Ok(())
    }
    fn show(&mut self, r: Rect, grey: bool) -> Result<(), Self::Error> {
        self.clock += Duration::from_millis(13);
        for row in r.y..r.bottom() {
            let d = row * WIDTH + r.x;
            self.panel.0[d..d + r.w].copy_from_slice(&self.memory[d..d + r.w]);
        }
        // GC16 from the warm table is not measured yet; take it as long as at 22 C.
        let ms = match (grey, self.fast) {
            (true, _) => 590,
            (false, true) => 175,
            (false, false) => 330,
        };
        self.busy_until = self.clock + Duration::from_millis(ms);
        Ok(())
    }
    fn fast_table(&mut self, on: bool) -> Result<(), Self::Error> {
        self.fast = on;
        self.clock += Duration::from_millis(19);
        Ok(())
    }
}

fn save_levels(path: &str, rect: Rect, px: &[u8], zoom: u32) {
    let img = GrayImage::from_fn(rect.w as u32 * zoom, rect.h as u32 * zoom, |x, y| {
        image::Luma([px[(y / zoom) as usize * rect.w + (x / zoom) as usize] * 17])
    });
    img.save(path).unwrap();
}

fn report(what: &str, updates: &[Update], took: std::time::Duration) {
    println!("{what}: {} update(s), pipeline {:.2} ms", updates.len(), took.as_secs_f64() * 1e3);
    for u in updates {
        println!(
            "  {:?} at ({}, {}) {}x{}: {} px changed, {} bytes at 4 bpp",
            u.waveform,
            u.rect.x,
            u.rect.y,
            u.rect.w,
            u.rect.h,
            u.changed_pixels,
            u.pixels.len().div_ceil(2)
        );
    }
}

fn main() {
    std::fs::create_dir_all("out").unwrap();
    init_platform();
    let mut state = DashState::new("10:42");
    let mut p = Pipeline::new(state.clone());
    let crisp = p.next.crisp_zones();

    // 1. The whole screen, straight to grey, then 16 levels.
    let t = Instant::now();
    let full = p.shown.render_rect(Rect::SCREEN, &crisp);
    println!("full screen render: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
    let mut histogram = [0usize; 16];
    full.iter().for_each(|&v| histogram[v as usize] += 1);
    println!("levels used: {histogram:?}");
    let mut panel = Panel(full);
    panel.save("out/1-full.png");

    // 2. Antialiasing: the sample block three ways, at 3x.
    let sample = Rect { x: 80, y: 1110, w: 1712, h: 250 };
    save_levels("out/2-aa-left-grey-right-1bit.png", sample, &p.shown.render_rect(sample, &crisp), 3);
    save_levels("out/2-aa-all-hard-edges.png", sample, &p.shown.render_rect_hard(sample), 3);

    // The same text three ways, stacked at 3x: antialiased; antialiased then thresholded
    // (a 1-bit zone); hinted 1-bit glyphs from the patched compiler, no zone.
    let (aa, one_bit) = p.next.sample_zones();
    let thresholded = p.shown.render_rect(aa, &[aa]);
    let hinted = p.shown.render_rect(one_bit, &crisp);
    let grey_in_hinted = hinted.iter().filter(|&&v| v != 0 && v != 15).count();
    println!("1-bit font column: {grey_in_hinted} grey pixels of {} (no zone applied)", hinted.len());
    let mut stack = p.shown.render_rect(aa, &crisp);
    stack.extend(thresholded);
    let w = aa.w.min(one_bit.w);
    for row in hinted.chunks(one_bit.w) {
        let mut r = row[..w].to_vec();
        r.resize(aa.w, 15);
        stack.extend(r);
    }
    save_levels("out/2-text-aa-threshold-hinted.png", Rect { h: aa.h * 3, ..aa }, &stack, 3);

    // The grey picture, 1:1 and dithered to 16 levels, at 2x.
    let pic = Rect { x: 1216, y: 327, w: 586, h: 470 };
    save_levels("out/2-picture-16-levels.png", pic, &p.shown.render_rect(pic, &crisp), 2);

    // 3. State changes: re-render, diff, classify.
    state.clock = "10:43".into();
    let t = Instant::now();
    let updates = p.advance(state.clone());
    report("clock 10:42 -> 10:43", &updates, t.elapsed());
    updates.iter().for_each(|u| panel.apply(u));
    panel.save_marked("out/3-clock-update.png", &updates);

    // A tap on the toggle goes through Slint's own touch handling.
    let tapped = std::rc::Rc::new(std::cell::Cell::new(false));
    let flag = tapped.clone();
    p.next.ui.on_toggle_tapped(move || flag.set(true));
    let z = p.next.toggle_zone();
    let t = Instant::now();
    p.next.tap(z.x + z.w / 2, z.y + z.h / 2);
    assert!(tapped.get(), "the tap did not reach the toggle");
    state.light_on = !state.light_on;
    let updates = p.advance(state.clone());
    report("tap on toggle", &updates, t.elapsed());
    updates.iter().for_each(|u| panel.apply(u));
    panel.save_marked("out/3-toggle-update.png", &updates);

    // A change that touches grey: the simulator must pick the grey waveform.
    p.next.ui.set_date("Saturday 5 December".into());
    p.shown.ui.set_date("Friday 4 December".into());
    let t = Instant::now();
    let updates = {
        let crisp = p.next.crisp_zones();
        let mut out = Vec::new();
        for (rect, new) in p.next.render_dirty(&crisp) {
            let old = p.shown.render_rect(rect, &crisp);
            out.extend(diff(rect, &old, &new));
        }
        p.shown.ui.set_date("Saturday 5 December".into());
        out
    };
    report("grey date line changes", &updates, t.elapsed());
    updates.iter().for_each(|u| panel.apply(u));
    panel.save_marked("out/3-date-update.png", &updates);

    // Speculative taps against a model of the controller: loads go to its image memory,
    // and only a display command copies an area of that memory onto the panel.
    let mut memory = panel.0.clone();
    let load = |memory: &mut Vec<u8>, rect: Rect, px: &[u8]| {
        for row in 0..rect.h {
            let d = (rect.y + row) * WIDTH + rect.x;
            memory[d..d + rect.w].copy_from_slice(&px[row * rect.w..][..rect.w]);
        }
    };
    let display = |panel: &mut Panel, memory: &Vec<u8>, rect: Rect| {
        for row in rect.y..rect.bottom() {
            let d = row * WIDTH + rect.x;
            panel.0[d..d + rect.w].copy_from_slice(&memory[d..d + rect.w]);
        }
    };
    let mut spec = p.speculate_toggle();
    load(&mut memory, spec.rect, &spec.pixels);
    let mut top_rows_safe = p.top_row_unchanged(&spec) as usize;
    let (mut guessed, mut extra) = (0, 0);
    for step in 0..6 {
        if step == 3 {
            // A clock tick in between. The armed command is finished first by driving
            // only the speculated area's top row, which must not change the panel.
            let before = panel.0.clone();
            display(&mut panel, &memory, Rect { h: 1, ..spec.rect });
            assert!(before == panel.0, "disarming changed the panel");
            state.clock = "10:44".into();
            for u in p.advance(state.clone()) {
                load(&mut memory, u.rect, &u.pixels);
                display(&mut panel, &memory, u.rect);
                if u.rect.intersects(&spec.rect) {
                    spec = p.speculate_toggle();
                    load(&mut memory, spec.rect, &spec.pixels);
                }
            }
        }
        // Touch: the waveform starts on the pre-loaded area before Slint has run.
        display(&mut panel, &memory, spec.rect);
        let z = p.next.toggle_zone();
        p.next.tap(z.x + z.w / 2, z.y + z.h / 2);
        state.light_on = !state.light_on;
        let rest = p.confirm(&spec);
        if rest.is_empty() { guessed += 1 } else { extra += rest.len() }
        for u in &rest {
            println!("  step {step}: extra {:?} {:?} {}x{} (speculated {:?})", u.waveform, (u.rect.x, u.rect.y), u.rect.w, u.rect.h, spec.rect);
        }
        for u in &rest {
            load(&mut memory, u.rect, &u.pixels);
            display(&mut panel, &memory, u.rect);
        }
        spec = p.speculate_toggle();
        load(&mut memory, spec.rect, &spec.pixels);
        top_rows_safe += p.top_row_unchanged(&spec) as usize;
    }
    println!("armed display commands: top row unchanged in {top_rows_safe} of 7 speculations");
    let fresh = p.shown.render_rect(Rect::SCREEN, &p.shown.crisp_zones());
    let wrong = fresh.iter().zip(&panel.0).filter(|(a, b)| a != b).count();
    for (i, (a, b)) in fresh.iter().zip(&panel.0).enumerate().filter(|(_, (a, b))| a != b).take(13) {
        println!("  differs at ({}, {}): panel {b}, fresh {a}", i % WIDTH, i / WIDTH);
    }
    println!("speculative taps: {guessed} of 6 needed nothing more, {extra} extra updates; panel vs fresh render: {wrong} pixels differ; clock reads {}", p.state.clock);

    // The panel after the partial updates must equal a fresh full render.
    let fresh = p.shown.render_rect(Rect::SCREEN, &p.shown.crisp_zones());
    let wrong = fresh.iter().zip(&panel.0).filter(|(a, b)| a != b).count();
    println!("panel vs fresh full render after 3 partial updates: {wrong} pixels differ");
    panel.save("out/4-final.png");

    // The touch latency experiment: the scheduler the device runs, against a model of the
    // controller with its measured costs.
    {
        use inkcore::experiment::{button_rect, Bench, VARIANTS};
        let mut st = p.state.clone();
        st.page = 1;
        for u in p.advance(st) {
            load(&mut memory, u.rect, &u.pixels);
            display(&mut panel, &memory, u.rect);
        }
        panel.save("out/5-experiment.png");
        let mut bench = Bench::new(p);
        // E pressed: the sixteen levels as columns. One row across its middle, read back.
        let f = 4;
        let dark = bench.dark_look(f);
        let r = bench.rect(f);
        save_levels("out/5-grey-columns.png", r, &dark, 1);
        let row = &dark[r.w * r.h / 2 / r.w * r.w..][..r.w];
        let mut levels: Vec<u8> = row.to_vec();
        levels.dedup();
        println!("E pressed, levels across its middle: {levels:?}");
        let mut m = Model { memory, panel, clock: Duration::ZERO, busy_until: Duration::ZERO, fast: false };

        // Each button tapped (90 ms) 1.5 s apart, then B held for 800 ms, then A and D
        // tapped quickly one after the other, then C pressed twice.
        let centre = |i: usize| {
            let r = button_rect(i);
            (r.x + r.w / 2, r.y + r.h / 2)
        };
        let mut script: Vec<(u64, Option<usize>)> = Vec::new();
        for i in 0..VARIANTS.len() {
            let t = 1000 + i as u64 * 1500;
            script.push((t, Some(i)));
            script.push((t + 90, None));
        }
        script.extend([(11000, Some(1)), (11800, None), (14000, Some(0)), (14080, None), (14150, Some(3)), (14230, None), (20000, Some(2)), (20300, None), (21500, Some(2)), (21800, None)]);
        let mut script = script.into_iter().peekable();
        let mut held = None;
        let mut steps = 0;
        loop {
            while let Some(&(t, ev)) = script.peek() {
                if m.clock < Duration::from_millis(t) {
                    break;
                }
                script.next();
                match ev {
                    Some(i) => {
                        let (x, y) = centre(i);
                        bench.touch(x, y, m.clock);
                        held = Some((i, m.clock));
                    }
                    None => {
                        // B held for 800 ms must be showing its dark look by now.
                        if matches!(held, Some((1, t)) if m.clock - t > Duration::from_millis(500)) {
                            let dark = bench.dark_look(1);
                            assert!(m.region(bench.rect(1)) == dark, "B is not dark while held");
                        }
                        bench.lift(m.clock);
                        held = None;
                    }
                }
            }
            let Ok(did) = bench.step(&mut m);
            steps += 1;
            if !did {
                m.clock += Duration::from_millis(1);
            }
            if script.peek().is_none() && bench.settled() {
                break;
            }
            assert!(steps < 1_000_000, "the experiment never settled");
        }
        let p = &mut bench.pipe;
        let fresh = p.shown.render_rect(Rect::SCREEN, &p.shown.crisp_zones());
        let wrong = fresh.iter().zip(&m.panel.0).filter(|(a, b)| a != b).count();
        println!("experiment settled at {:.1} s; panel vs fresh render: {wrong} pixels differ", m.clock.as_secs_f64());
        assert!(wrong == 0, "the panel does not match the state");
        m.panel.save("out/5-experiment-after.png");
    }
}
