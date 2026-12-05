//! Spike, device half: the same pipeline as the desktop, driving the reTerminal E1003.

mod it8951;

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::Result;
use esp_idf_svc::hal::delay::{FreeRtos, BLOCK};
use esp_idf_svc::hal::gpio::{PinDriver, Pull};
use esp_idf_svc::hal::i2c::{I2cConfig, I2cDriver};
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::hal::spi::config::Config as SpiConfig;
use esp_idf_svc::hal::spi::config::DriverConfig as SpiDriverConfig;
use esp_idf_svc::hal::spi::{Dma, SpiBusDriver, SpiDriver};
use esp_idf_svc::hal::units::FromValueType;
use esp_idf_svc::sys;

use inkcore::{DashState, Pipeline, Rect, Speculation, Update, Waveform};
use it8951::{It8951, Mode};

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

fn heap(what: &str) {
    unsafe {
        println!(
            "heap [{what}]: internal free {} (lowest {}), psram free {} (lowest {})",
            sys::heap_caps_get_free_size(sys::MALLOC_CAP_INTERNAL),
            sys::heap_caps_get_minimum_free_size(sys::MALLOC_CAP_INTERNAL),
            sys::heap_caps_get_free_size(sys::MALLOC_CAP_SPIRAM),
            sys::heap_caps_get_minimum_free_size(sys::MALLOC_CAP_SPIRAM),
        );
    }
}

/// GT911 touch controller: the first touch point, if a finger is down.
struct Touch<'d> {
    i2c: I2cDriver<'d>,
    addr: u8,
}

impl Touch<'_> {
    fn read(&mut self, reg: u16, out: &mut [u8]) -> Result<()> {
        Ok(self.i2c.write_read(self.addr, &reg.to_be_bytes(), out, BLOCK)?)
    }
    fn point(&mut self) -> Result<Option<(u16, u16)>> {
        let mut status = [0u8];
        self.read(0x814E, &mut status)?;
        if status[0] & 0x80 == 0 {
            return Ok(None);
        }
        let mut p = [0u8; 4];
        if status[0] & 0x0f > 0 {
            self.read(0x8150, &mut p)?;
        }
        self.i2c.write(self.addr, &[0x81, 0x4E, 0], BLOCK)?;
        if status[0] & 0x0f == 0 {
            return Ok(None);
        }
        Ok(Some((u16::from_le_bytes([p[0], p[1]]), u16::from_le_bytes([p[2], p[3]]))))
    }
}

fn send(epd: &mut It8951, pipe: &Pipeline, updates: &[Update], since: Instant, what: &str) -> Result<()> {
    let tm = pipe.timing;
    println!(
        "{what}: pipeline {:.1} ms = draw new {:.1} + draw old {:.1} + diff {:.1}",
        ms(since.elapsed()), ms(tm.render_new), ms(tm.render_old), ms(tm.diff)
    );
    for u in updates {
        let r = u.rect;
        let t = Instant::now();
        epd.load(r.x as u16, r.y as u16, r.w as u16, r.h as u16, &u.pixels)?;
        let loaded = t.elapsed();
        let mode = match u.waveform {
            Waveform::Fast => Mode::Du,
            // This panel's waveform file holds only INIT, DU and GC16: GL16 does nothing.
            Waveform::Grey => Mode::Gc16,
        };
        let commanded = since.elapsed();
        let (sent, busy) = epd.display(r.x as u16, r.y as u16, r.w as u16, r.h as u16, mode)?;
        let lut = epd.wait_idle()?;
        println!(
            "{what}: {:?} ({mode:?}) at ({}, {}) {}x{}, {} px changed | load {:.1} ms | display command \
             issued {:.1} ms after the event | command {:.1} ms, busy {:.0} ms, then engine {:.0} ms | \
             done {:.0} ms after the event",
            u.waveform, r.x, r.y, r.w, r.h, u.changed_pixels, ms(loaded), ms(commanded),
            ms(sent), ms(busy), ms(lut), ms(since.elapsed())
        );
    }
    Ok(())
}

fn run() -> Result<()> {
    let p = Peripherals::take()?;
    heap("boot");

    // Power: 1.8 V logic for the controller, then the panel supply.
    let mut ite_enable = PinDriver::output(p.pins.gpio21)?;
    let mut epd_enable = PinDriver::output(p.pins.gpio11)?;
    // Cut both rails first: an ESP32 reset alone leaves the controller in whatever state
    // it was in.
    ite_enable.set_low()?;
    epd_enable.set_low()?;
    FreeRtos::delay_ms(300);
    ite_enable.set_high()?;
    epd_enable.set_high()?;
    // The SD card shares the bus: keep it deselected.
    let mut sd_cs = PinDriver::output(p.pins.gpio14)?;
    sd_cs.set_high()?;
    FreeRtos::delay_ms(50);

    let spi = SpiDriver::new(
        p.spi2,
        p.pins.gpio7,
        p.pins.gpio9,
        Some(p.pins.gpio8),
        &SpiDriverConfig::new().dma(Dma::Auto(4096)),
    )?;
    let bus = SpiBusDriver::new(spi, &SpiConfig::new().baudrate(10.MHz().into()))?;
    let cs = PinDriver::output(p.pins.gpio10)?;
    let hrdy = PinDriver::input(p.pins.gpio13, Pull::Up)?;
    let reset = PinDriver::output(p.pins.gpio12)?;
    let mut epd = It8951::new(bus, cs, hrdy, reset);

    let t = Instant::now();
    let info = epd.init(1400, 22)?;
    println!(
        "IT8951 up in {:.0} ms: {}x{}, firmware '{}', waveform '{}'",
        ms(t.elapsed()), info.width, info.height, info.firmware.trim(), info.lut.trim()
    );

    let i2c = I2cDriver::new(
        p.i2c0,
        p.pins.gpio19,
        p.pins.gpio20,
        &I2cConfig::new().baudrate(400.kHz().into()),
    )?;
    let mut touch = Touch { i2c, addr: 0x5d };
    let mut id = [0u8; 4];
    if touch.read(0x8140, &mut id).is_err() {
        touch.addr = 0x14;
        touch.read(0x8140, &mut id)?;
    }
    let mut res = [0u8; 4];
    touch.read(0x8048, &mut res)?;
    println!(
        "touch: GT{} at 0x{:02x}, reports {}x{}",
        String::from_utf8_lossy(&id).trim_end_matches('\0'),
        touch.addr,
        u16::from_le_bytes([res[0], res[1]]),
        u16::from_le_bytes([res[2], res[3]]),
    );
    let touch_int = PinDriver::input(p.pins.gpio2, Pull::Floating)?;

    // The UI.
    let t = Instant::now();
    inkcore::init_platform();
    let mut state = DashState { clock: "10:42".into(), light_on: false };
    let mut pipe = Pipeline::new(state.clone());
    println!("Slint: two UI instances ready in {:.0} ms", ms(t.elapsed()));
    heap("ui ready");
    let tapped = Rc::new(Cell::new(false));
    let flag = tapped.clone();
    pipe.next.ui.on_toggle_tapped(move || flag.set(true));

    // First frame: clear, then the whole screen in bands so no full framebuffer exists.
    let t = Instant::now();
    let (_, busy) = epd.display(0, 0, it8951::WIDTH, it8951::HEIGHT, Mode::Init)?;
    let lut = epd.wait_idle()?;
    println!("clear: busy {:.0} ms, engine {:.0} ms, total {:.0} ms", ms(busy), ms(lut), ms(t.elapsed()));
    let crisp = pipe.next.crisp_zones();
    let (mut render, mut load) = (Duration::ZERO, Duration::ZERO);
    const BAND: usize = 108;
    for y in (0..inkcore::HEIGHT).step_by(BAND) {
        let rect = Rect { x: 0, y, w: inkcore::WIDTH, h: BAND.min(inkcore::HEIGHT - y) };
        let t = Instant::now();
        let px = pipe.shown.render_rect(rect, &crisp);
        render += t.elapsed();
        let t = Instant::now();
        epd.load(0, y as u16, rect.w as u16, rect.h as u16, &px)?;
        load += t.elapsed();
    }
    let (_, busy) = epd.display(0, 0, it8951::WIDTH, it8951::HEIGHT, Mode::Gc16)?;
    let lut = epd.wait_idle()?;
    println!(
        "full screen: render {:.0} ms, load {:.0} ms, display busy {:.0} ms, engine {:.0} ms",
        ms(render), ms(load), ms(busy), ms(lut)
    );
    heap("first frame shown");

    // The panel's real temperature, from the SHT40 on the same I2C bus.
    let celsius = {
        touch.i2c.write(0x44, &[0xFD], BLOCK)?;
        FreeRtos::delay_ms(10);
        let mut b = [0u8; 6];
        touch.i2c.read(0x44, &mut b, BLOCK)?;
        -45.0 + 175.0 * u16::from_be_bytes([b[0], b[1]]) as f32 / 65535.0
    };
    let room = celsius.round() as u16;
    epd.set_temperature(room)?;
    println!("temperature: {celsius:.1} C, declared {room} C");

    // Command cost with one transaction per command and one for its arguments.
    let t = Instant::now();
    epd.set_temperature(room)?;
    epd.wait()?;
    println!("command cost: temperature command (3 words) {:.2} ms", ms(t.elapsed()));

    if PROBE_WAVEFORMS {
        probe_waveforms(&mut epd, pipe.next.toggle_zone().aligned(), room)?;
    }

    let z = pipe.next.toggle_zone().aligned();
    epd.take_stats();
    let t = Instant::now();
    epd.start(z.x as u16, z.y as u16, z.w as u16, z.h as u16, Mode::Du)?;
    let sent = t.elapsed();
    let per: Vec<String> = epd.per_word.iter().map(|d| format!("{:.2}", ms(*d))).collect();
    let (waiting, writing, words) = epd.take_stats();
    epd.wait()?;
    println!("display command, wait before each word (ms): {}", per.join(" "));
    // The same once more, after a pause, and right after another command.
    FreeRtos::delay_ms(500);
    epd.take_stats();
    epd.start(z.x as u16, z.y as u16, z.w as u16, z.h as u16, Mode::Du)?;
    let per: Vec<String> = epd.per_word.iter().map(|d| format!("{:.2}", ms(*d))).collect();
    epd.take_stats();
    epd.wait()?;
    println!("again after 500 ms idle (ms): {}", per.join(" "));
    println!(
        "display command: {:.2} ms for {words} words = waiting for ready {:.2} ms + SPI writes {:.2} ms",
        ms(sent), ms(waiting), ms(writing)
    );

    // The touch controller's own report interval, and what one read costs us.
    let mut rate = [0u8];
    touch.read(0x8056, &mut rate)?;
    let t = Instant::now();
    for _ in 0..20 {
        let _ = touch.point();
    }
    println!(
        "touch: reports every {} ms; one status read {:.2} ms",
        5 + (rate[0] & 0x0f) as u32,
        ms(t.elapsed()) / 20.0
    );

    // Prepare the toggle's next state and park it in the controller's image memory.
    let t = Instant::now();
    let mut spec = pipe.speculate_toggle();
    let drawn = t.elapsed();
    let r = spec.rect;
    epd.load(r.x as u16, r.y as u16, r.w as u16, r.h as u16, &spec.pixels)?;
    println!("speculation: drawn {:.1} ms, loaded {:.1} ms (idle work)", ms(drawn), ms(t.elapsed() - drawn));
    let mut temp = Temperature { room, fast_armed: false, dirty: None, last_touch: Instant::now() };
    let t = Instant::now();
    temp.for_touch(&mut epd)?;
    epd.wait()?;
    println!("fast touch table armed ({:?} C declared) in {:.0} ms", FAST_TOUCH_CELSIUS, ms(t.elapsed()));
    let t = Instant::now();
    arm_for(&mut epd, &mut pipe, &spec)?;
    println!("display command armed: {} in {:.1} ms", epd.is_armed(), ms(t.elapsed()));

    // Simulated touches. Each starts with a real touch-controller read (no finger, so it
    // reports nothing), then carries on as if it had reported the centre of the toggle.
    for i in 0..6 {
        if i == 3 {
            // A clock tick in between, through the normal path.
            let t = Instant::now();
            state.clock = "10:43".into();
            let mut s = pipe.state.clone();
            s.clock = state.clock.clone();
            let updates = pipe.advance(s);
            let overlaps = updates.iter().any(|u| u.rect.intersects(&spec.rect));
            temp.for_other(&mut epd)?;
            send(&mut epd, &pipe, &updates, t, "clock tick")?;
            // Re-arm now, while idle, not when the next touch comes.
            temp.for_touch(&mut epd)?;
            let (n, d) = (epd.disarms, epd.disarm_time);
            println!("  disarms so far: {n}, {:.0} ms in all", ms(d));
            if overlaps {
                spec = pipe.speculate_toggle();
                let r = spec.rect;
                epd.load(r.x as u16, r.y as u16, r.w as u16, r.h as u16, &spec.pixels)?;
            }
            arm_for(&mut epd, &mut pipe, &spec)?;
        }
        // A pause between touches, as a person would leave (the clock tick above, when
        // there is one, falls in it).
        FreeRtos::delay_ms(700);
        let t0 = Instant::now();
        let _ = touch.point();
        let read = t0.elapsed();
        let z = pipe.next.toggle_zone();
        let (tx, ty) = (z.x + z.w / 2, z.y + z.h / 2);
        spec = touched(&mut epd, &mut pipe, &tapped, &mut temp, spec, tx, ty, t0, read)?;
        state.light_on = pipe.state.light_on;
    }
    heap("after simulated touches");
    while temp.dirty.is_some() {
        temp.idle(&mut epd)?;
        FreeRtos::delay_ms(50);
    }
    if !epd.is_armed() {
        arm_for(&mut epd, &mut pipe, &spec)?;
    }
    println!("disarms: {} ({:.0} ms in all); armed again: {}", epd.disarms, ms(epd.disarm_time), epd.is_armed());
    println!("ready: tap the toggle");
    let mut down = false;
    let mut minute = 43;
    let mut last_tick = Instant::now();
    loop {
        // The GT911 pulls its interrupt line when it has a report.
        let _ = touch_int.is_high();
        match touch.point() {
            Ok(Some((tx, ty))) if !down => {
                down = true;
                let t0 = Instant::now();
                println!("touch at ({tx}, {ty})");
                spec = touched(&mut epd, &mut pipe, &tapped, &mut temp, spec, tx as usize, ty as usize, t0, Duration::ZERO)?;
                state.light_on = pipe.state.light_on;
            }
            Ok(Some(_)) => {}
            Ok(None) => down = false,
            Err(e) => println!("touch read failed: {e}"),
        }
        if last_tick.elapsed() > Duration::from_secs(60) {
            last_tick = Instant::now();
            minute = (minute + 1) % 60;
            state.clock = format!("10:{minute:02}");
            let t = Instant::now();
            let mut s = pipe.state.clone();
            s.clock = state.clock.clone();
            let updates = pipe.advance(s);
            let overlaps = updates.iter().any(|u| u.rect.intersects(&spec.rect));
            temp.for_other(&mut epd)?;
            send(&mut epd, &pipe, &updates, t, "clock tick")?;
            // Re-arm now, while idle, not when the next touch comes.
            temp.for_touch(&mut epd)?;
            let (n, d) = (epd.disarms, epd.disarm_time);
            println!("  disarms so far: {n}, {:.0} ms in all", ms(d));
            if overlaps {
                spec = pipe.speculate_toggle();
                let r = spec.rect;
                epd.load(r.x as u16, r.y as u16, r.w as u16, r.h as u16, &spec.pixels)?;
            }
            arm_for(&mut epd, &mut pipe, &spec)?;
        }
        temp.idle(&mut epd)?;
        if !epd.is_armed() && temp.dirty.is_none() {
            arm_for(&mut epd, &mut pipe, &spec)?;
        }
        FreeRtos::delay_ms(1);
    }
}

/// Measure every waveform mode number the controller accepts, and DU against the
/// declared temperature, on `r`. Declaring a temperature above the real one is done here
/// only to measure; it under-drives the ink.
const PROBE_WAVEFORMS: bool = false;

fn probe_waveforms(epd: &mut It8951, r: Rect, room: u16) -> Result<()> {
    let (x, y, w, h) = (r.x as u16, r.y as u16, r.w as u16, r.h as u16);
    for mode in 0..16u16 {
        FreeRtos::delay_ms(300);
        let busy = epd.display_raw(x, y, w, h, mode)?;
        println!("probe: mode {mode} busy {:.0} ms", ms(busy));
    }
    for temp in [room, 40, 45, 50, 55, 60] {
        epd.set_temperature(temp)?;
        FreeRtos::delay_ms(300);
        let du = epd.display_raw(x, y, w, h, Mode::Du as u16)?;
        FreeRtos::delay_ms(300);
        let gc = epd.display_raw(x, y, w, h, Mode::Gc16 as u16)?;
        println!("probe: declared {temp} C: DU busy {:.0} ms, GC16 busy {:.0} ms", ms(du), ms(gc));
    }
    // Back to the measured temperature, and leave the area clean.
    epd.set_temperature(room)?;
    FreeRtos::delay_ms(300);
    epd.display_raw(x, y, w, h, Mode::Gc16 as u16)?;
    Ok(())
}

/// Touch updates use the DU waveform the controller picks for a declared temperature of
/// this many degrees, whatever the room is: about 175 ms instead of about 330 ms at
/// 22 C. It under-drives the ink (blacks may be greyer, ghosts may stay), so once the
/// screen has been left alone for `CLEANUP_AFTER`, the touched area gets one GC16 at the
/// real temperature. `None` keeps the real temperature for everything.
const FAST_TOUCH_CELSIUS: Option<u16> = Some(45);
const CLEANUP_AFTER: Duration = Duration::from_secs(5);

/// Which waveform table the controller has loaded, and what needs cleaning up.
struct Temperature {
    room: u16,
    fast_armed: bool,
    dirty: Option<Rect>,
    last_touch: Instant,
}

impl Temperature {
    /// Before a touch update: the fast table, if configured. Normally already loaded.
    fn for_touch(&mut self, epd: &mut It8951) -> Result<()> {
        if let (Some(fast), false) = (FAST_TOUCH_CELSIUS, self.fast_armed) {
            epd.set_temperature(fast)?;
            self.fast_armed = true;
        }
        Ok(())
    }
    /// Before any other update: the real table.
    fn for_other(&mut self, epd: &mut It8951) -> Result<()> {
        if self.fast_armed {
            epd.set_temperature(self.room)?;
            self.fast_armed = false;
        }
        Ok(())
    }
    fn touched(&mut self, r: Rect) {
        if FAST_TOUCH_CELSIUS.is_some() {
            self.dirty = Some(match self.dirty {
                Some(d) => {
                    let x = d.x.min(r.x);
                    let y = d.y.min(r.y);
                    Rect { x, y, w: d.right().max(r.right()) - x, h: d.bottom().max(r.bottom()) - y }
                }
                None => r,
            });
        }
        self.last_touch = Instant::now();
    }
    /// When idle long enough: redo the touched area properly, then re-arm the fast table
    /// so the next touch pays nothing for it.
    fn idle(&mut self, epd: &mut It8951) -> Result<()> {
        if let Some(d) = self.dirty {
            if self.last_touch.elapsed() >= CLEANUP_AFTER {
                self.for_other(epd)?;
                let t = Instant::now();
                epd.start(d.x as u16, d.y as u16, d.w as u16, d.h as u16, Mode::Gc16)?;
                epd.wait()?;
                println!("cleanup: GC16 at the real temperature on {}x{} took {:.0} ms", d.w, d.h, ms(t.elapsed()));
                self.dirty = None;
                self.for_touch(epd)?;
            }
        }
        Ok(())
    }
}

/// Arm the display command for the speculated area, if finishing it early would be
/// harmless (its top row is the same before and after).
fn arm_for(epd: &mut It8951, pipe: &mut Pipeline, spec: &Speculation) -> Result<()> {
    if pipe.top_row_unchanged(spec) {
        let r = spec.rect;
        epd.arm(r.x as u16, r.y as u16, r.w as u16)?;
    }
    Ok(())
}

/// A touch at (x, y), first reported at `t0`. If it lands on the speculated area the
/// waveform starts at once from what is already in the controller; Slint catches up while
/// the panel is busy, and anything the speculation missed follows. Returns the next
/// speculation, already loaded.
#[allow(clippy::too_many_arguments)]
fn touched(
    epd: &mut It8951,
    pipe: &mut Pipeline,
    tapped: &Cell<bool>,
    temp: &mut Temperature,
    spec: Speculation,
    x: usize,
    y: usize,
    t0: Instant,
    read: Duration,
) -> Result<Speculation> {
    let r = spec.rect;
    if !r.contains_point(x, y) {
        pipe.next.tap(x, y);
        return Ok(spec);
    }
    temp.for_touch(epd)?;
    temp.touched(r);
    let armed = epd.is_armed();
    if armed {
        epd.fire(r.h as u16, Mode::Du)?;
    } else {
        epd.start(r.x as u16, r.y as u16, r.w as u16, r.h as u16, Mode::Du)?;
    }
    let started = t0.elapsed();
    pipe.next.tap(x, y);
    let hit = tapped.replace(false);
    let rest = pipe.confirm(&spec);
    let caught_up = t0.elapsed();
    // The panel is busy for the whole waveform; draw the next guess meanwhile.
    let t = Instant::now();
    let next = pipe.speculate_toggle();
    let drawn = t.elapsed();
    epd.wait()?;
    let done = t0.elapsed();
    println!(
        "touch: read {:.2} ms | waveform started {:.2} ms after the report ({}) | Slint caught up \
         {:.1} ms (hit {hit}, {} more update(s)) | waveform done {:.0} ms",
        ms(read), ms(started), if armed { "armed" } else { "full command" }, ms(caught_up), rest.len(), ms(done)
    );
    if !rest.is_empty() {
        temp.for_other(epd)?;
        send(epd, pipe, &rest, t0, "touch, correction")?;
        temp.for_touch(epd)?;
    }
    let t = Instant::now();
    let n = next.rect;
    epd.load(n.x as u16, n.y as u16, n.w as u16, n.h as u16, &next.pixels)?;
    arm_for(epd, pipe, &next)?;
    println!(
        "  next speculation ready {:.0} ms after the report (drawn {:.0} ms during the waveform, loaded {:.0} ms after it)",
        ms(t0.elapsed()), ms(drawn), ms(t.elapsed())
    );
    Ok(next)
}

fn main() {
    sys::link_patches();
    // Slint's layout and rendering want more stack than the main task has.
    std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(|| {
            if let Err(e) = run() {
                println!("fatal: {e:?}");
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
