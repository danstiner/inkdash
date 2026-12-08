//! The calibration page: five targets, tapped in order, each tap marked and the touch map fitted.

use std::time::{Duration, Instant};

use esp_idf_svc::hal::delay::FreeRtos;
use gt911::{Gt911, Report};
use it8951::{Area, Mode};
use render::{E1003, Frame, calibration};

use crate::board::Board;
use crate::heap;

/// Side of the ink square drawn on each tap.
const MARK: u16 = 36;
const TAPS: usize = 5;
/// One FreeRTOS tick at the default 100 Hz; the GT911 reports every 10 ms.
const POLL_MS: u32 = 10;
/// Reports older than the frame must not count: the controller has to stay quiet this long first.
const QUIET_MS: u32 = 50;
const DRAIN_LIMIT_MS: u32 = 5_000;
const LIFT_AFTER: Duration = Duration::from_millis(100);
const HEARTBEAT: Duration = Duration::from_secs(5);
const ERROR_EVERY: Duration = Duration::from_secs(1);

pub fn run(board: &mut Board, touch: &Gt911) -> anyhow::Result<()> {
    let panel = E1003;
    let whole = Area {
        x: 0,
        y: 0,
        w: panel.width,
        h: panel.height,
    };

    let t = Instant::now();
    board.panel.start(whole, Mode::Init)?;
    board.panel.wait()?;
    log::info!("clear [INIT]: {} ms", t.elapsed().as_millis());

    let mut frame = calibration::frame(&panel);
    let t = Instant::now();
    board.panel.load(whole, &frame.levels, || {})?;
    log::info!("load [calibration frame]: {} ms", t.elapsed().as_millis());
    let t = Instant::now();
    // DU straight after the INIT clear leaves thin lines grey; GC16 draws them solid.
    board.panel.start(whole, Mode::Gc16)?;
    board.panel.wait()?;
    log::info!("show [GC16]: {} ms", t.elapsed().as_millis());

    // A finger still down, or a report from before the frame, must not count as a tap.
    let (mut quiet, mut waited, mut held) = (0, 0, false);
    while quiet < QUIET_MS && waited < DRAIN_LIMIT_MS {
        FreeRtos::delay_ms(POLL_MS);
        waited += POLL_MS;
        match touch.poll(&mut board.i2c) {
            Ok(Report::Touching { .. }) => (quiet, held) = (0, true),
            Ok(Report::Nothing | Report::Lifted) => (quiet, held) = (quiet + POLL_MS, false),
            Err(_) => quiet = 0,
        }
    }
    log::info!("touch: quiet after {waited} ms");

    let mut taps = [(0u16, 0u16); TAPS];
    let mut n = 0;
    // A finger held through the drain is not a tap.
    let mut down = held;
    let mut last_touching = Instant::now();
    let mut last_beat = Instant::now();
    let mut last_error: Option<Instant> = None;
    while n < TAPS {
        FreeRtos::delay_ms(POLL_MS);
        if last_beat.elapsed() >= HEARTBEAT {
            last_beat = Instant::now();
            heap::log(&format!("calibrate: waiting for tap {}", n + 1));
        }
        // A lift report can be lost; no touch report for this long means the finger is up.
        if down && last_touching.elapsed() >= LIFT_AFTER {
            down = false;
        }
        match touch.poll(&mut board.i2c) {
            Ok(Report::Touching { .. }) if down => last_touching = Instant::now(),
            Ok(Report::Touching { x, y, .. }) => {
                down = true;
                last_touching = Instant::now();
                taps[n] = (x, y);
                n += 1;
                match panel.touch.to_screen(&panel, (x, y)) {
                    Some(at) => {
                        log::info!("tap {n}: raw ({x}, {y}) -> ({}, {})", at.0, at.1);
                        if let Err(e) = mark(board, &mut frame, at) {
                            log::error!("mark: {e:?}");
                        }
                    }
                    None => log::info!("tap {n}: raw ({x}, {y}) -> off the screen"),
                }
            }
            Ok(Report::Lifted) => down = false,
            Ok(_) => {}
            Err(e) => {
                if last_error.is_none_or(|t| t.elapsed() >= ERROR_EVERY) {
                    last_error = Some(Instant::now());
                    log::error!("touch: {e:?}");
                }
            }
        }
    }

    let fit = calibration::fit(&panel, &taps);
    log::info!(
        "fit: swap {}, mirror x {}, mirror y {}; worst {} px; offset ({}, {})",
        fit.map.swap,
        fit.map.mirror_x,
        fit.map.mirror_y,
        fit.worst,
        fit.offset.0,
        fit.offset.1
    );
    Ok(())
}

/// Draws a black square centred on `at`, in an area wide enough for the panel's x alignment.
fn mark(board: &mut Board, frame: &mut Frame, at: (u16, u16)) -> anyhow::Result<()> {
    let p = frame.panel;
    let half = MARK / 2;
    let x0 = at.0.saturating_sub(half).min(p.width - MARK);
    let y0 = at.1.saturating_sub(half).min(p.height - MARK);
    for y in y0..y0 + MARK {
        frame.row_mut(y)[usize::from(x0)..usize::from(x0 + MARK)].fill(0);
    }
    let ax = x0 / p.align_x * p.align_x;
    let right = (x0 + MARK).div_ceil(p.align_x) * p.align_x;
    let area = Area {
        x: ax,
        y: y0,
        w: right.min(p.width) - ax,
        h: MARK,
    };
    let mut levels = Vec::with_capacity(usize::from(area.w * area.h));
    for y in area.y..area.y + area.h {
        let row = &frame.levels[usize::from(y) * usize::from(p.width)..][..usize::from(p.width)];
        levels.extend_from_slice(&row[usize::from(area.x)..usize::from(area.x + area.w)]);
    }
    let t = Instant::now();
    board.panel.wait()?;
    let waited = t.elapsed().as_millis();
    let t = Instant::now();
    board.panel.load(area, &levels, || {})?;
    let loaded = t.elapsed().as_millis();
    board.panel.start(area, Mode::Du)?;
    log::info!(
        "mark [{},{} {}x{}]: waited {waited} ms, load {loaded} ms, show started",
        area.x,
        area.y,
        area.w,
        area.h
    );
    Ok(())
}
