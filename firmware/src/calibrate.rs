//! The calibration page: five targets, tapped in order, each tap marked and the touch map fitted.

use std::time::Instant;

use esp_idf_svc::hal::delay::FreeRtos;
use gt911::{Gt911, Report};
use it8951::{Area, Mode};
use render::{E1003, Frame, calibration};

use crate::board::Board;

/// Side of the ink square drawn on each tap.
const MARK: u16 = 36;
const TAPS: usize = 5;
const POLL_MS: u32 = 4;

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
    board.panel.start(whole, Mode::Du)?;
    board.panel.wait()?;
    log::info!("show [DU]: {} ms", t.elapsed().as_millis());

    let mut taps = [(0u16, 0u16); TAPS];
    let mut n = 0;
    let mut down = false;
    while n < TAPS {
        FreeRtos::delay_ms(POLL_MS);
        match touch.poll(&mut board.i2c) {
            Ok(Report::Touching { x, y, .. }) if !down => {
                down = true;
                taps[n] = (x, y);
                n += 1;
                match panel.touch.to_screen(&panel, (x, y)) {
                    Some(at) => {
                        log::info!("tap {n}: raw ({x}, {y}) -> ({}, {})", at.0, at.1);
                        mark(board, &mut frame, at)?;
                    }
                    None => log::info!("tap {n}: raw ({x}, {y}) -> off the screen"),
                }
            }
            Ok(Report::Lifted) => down = false,
            Ok(_) => {}
            Err(e) => log::error!("touch: {e:?}"),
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
    board.panel.wait()?;
    board.panel.load(area, &levels, || {})?;
    board.panel.start(area, Mode::Du)?;
    Ok(())
}
