//! The calibration page: five targets, tapped in order, each tap marked and the touch map fitted.

use std::time::{Duration, Instant};

use gt911::Report;
use it8951::{Area, Mode};
use render::{E1003, Frame, Rect, calibration};

use crate::board::Board;
use crate::heap;
use crate::io::Io;

/// Side of the ink square drawn on each tap.
const MARK: u16 = 36;
const TAPS: usize = 5;
/// Reports older than the frame must not count: the controller has to stay quiet this long first.
const QUIET: Duration = Duration::from_millis(50);
const DRAIN_LIMIT: Duration = Duration::from_secs(5);
const LIFT_AFTER: Duration = Duration::from_millis(100);
const HEARTBEAT: Duration = Duration::from_secs(5);

pub fn run(board: &mut Board, io: &Io) -> anyhow::Result<()> {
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
    log::debug!(target: "panel", "clear [INIT]: {} ms", t.elapsed().as_millis());

    let mut frame = calibration::frame(&panel);
    let t = Instant::now();
    board.panel.load(whole, &frame.levels, || {})?;
    log::debug!(target: "panel", "load [calibration frame]: {} ms", t.elapsed().as_millis());
    let t = Instant::now();
    // DU straight after the INIT clear leaves thin lines grey; GC16 draws them solid.
    board.panel.start(whole, Mode::Gc16)?;
    board.panel.wait()?;
    log::debug!(target: "panel", "show [GC16]: {} ms", t.elapsed().as_millis());

    // A finger still down, or a report from before the frame, must not count as a tap.
    let start = Instant::now();
    let mut last_report = start;
    let mut held = false;
    while last_report.elapsed() < QUIET && start.elapsed() < DRAIN_LIMIT {
        match io.next(QUIET.saturating_sub(last_report.elapsed())) {
            Some((Report::Touching { .. }, _)) => (last_report, held) = (Instant::now(), true),
            Some(_) => held = false,
            None => {}
        }
    }
    log::debug!(target: "touch", "quiet after {} ms", start.elapsed().as_millis());

    let mut taps = [(0u16, 0u16); TAPS];
    let mut n = 0;
    // A finger held through the drain is not a tap.
    let mut down = held;
    let mut last_touching = Instant::now();
    let mut last_beat = Instant::now();
    while n < TAPS {
        // Wake for the next report, the lift rule or the heartbeat, whichever is first.
        let mut wait = HEARTBEAT.saturating_sub(last_beat.elapsed());
        if down {
            wait = wait.min(LIFT_AFTER.saturating_sub(last_touching.elapsed()));
        }
        let report = io.next(wait);
        if last_beat.elapsed() >= HEARTBEAT {
            last_beat = Instant::now();
            heap::log(&format!("calibrate: waiting for tap {}", n + 1));
        }
        // A lift report can be lost; no touch report for this long means the finger is up.
        if down && last_touching.elapsed() >= LIFT_AFTER {
            down = false;
        }
        match report {
            Some((Report::Touching { .. }, _)) if down => last_touching = Instant::now(),
            Some((Report::Touching { x, y, .. }, read_at)) => {
                down = true;
                last_touching = Instant::now();
                taps[n] = (x, y);
                n += 1;
                match panel.touch.to_screen(&panel, (x, y)) {
                    Some(at) => {
                        log::info!(
                            target: "touch",
                            "tap {n}: raw ({x}, {y}) -> ({}, {})", at.0, at.1
                        );
                        if let Err(e) = mark(board, &mut frame, at, read_at) {
                            log::error!(target: "touch", "mark: {e:?}");
                        }
                        // The reports read during the mark are queued and come next.
                        last_touching = Instant::now();
                    }
                    None => log::info!(
                        target: "touch",
                        "tap {n}: raw ({x}, {y}) -> off the screen"
                    ),
                }
            }
            Some((Report::Lifted, _)) => down = false,
            _ => {}
        }
    }

    let fit = calibration::fit(&panel, &taps);
    log::info!(
        target: "touch",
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
fn mark(
    board: &mut Board,
    frame: &mut Frame,
    at: (u16, u16),
    touched: Instant,
) -> anyhow::Result<()> {
    let p = frame.panel;
    let half = MARK / 2;
    let x0 = at.0.saturating_sub(half).min(p.width - MARK);
    let y0 = at.1.saturating_sub(half).min(p.height - MARK);
    frame.fill(Rect::new(x0, y0, MARK, MARK), 0);
    let ax = x0 / p.align_x * p.align_x;
    let right = (x0 + MARK).div_ceil(p.align_x) * p.align_x;
    let area = Area {
        x: ax,
        y: y0,
        w: right.min(p.width) - ax,
        h: MARK,
    };
    let levels = frame.area(Rect::new(area.x, area.y, area.w, area.h));
    let t = Instant::now();
    board.panel.wait()?;
    let waited = t.elapsed().as_millis();
    let t = Instant::now();
    board.panel.load(area, &levels, || {})?;
    let loaded = t.elapsed().as_millis();
    board.panel.start(area, Mode::Du)?;
    log::debug!(
        target: "panel",
        "mark [{},{} {}x{}]: waited {waited} ms, load {loaded} ms, show started {} ms after the touch",
        area.x,
        area.y,
        area.w,
        area.h,
        touched.elapsed().as_millis()
    );
    Ok(())
}
