use crate::{Frame, Panel};

/// How a touch report's axes lie against the screen's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TouchMap {
    pub swap: bool,
    pub mirror_x: bool,
    pub mirror_y: bool,
}

impl TouchMap {
    /// The screen pixel for a raw report: swap, then mirror; `None` off the screen.
    pub fn to_screen(&self, panel: &Panel, raw: (u16, u16)) -> Option<(u16, u16)> {
        let (mut x, mut y) = if self.swap { (raw.1, raw.0) } else { raw };
        if x >= panel.width || y >= panel.height {
            return None;
        }
        if self.mirror_x {
            x = panel.width - 1 - x;
        }
        if self.mirror_y {
            y = panel.height - 1 - y;
        }
        Some((x, y))
    }
}

/// The page that finds the map: five targets, tapped in order.
pub mod calibration {
    use super::*;
    use crate::Rect;

    const SIZE: u16 = 72;
    const INSET: u16 = 108;
    const DOT: u16 = 8;
    const PITCH: u16 = 12;

    /// The four corners in order (top-left, top-right, bottom-right, bottom-left), then one off centre.
    pub fn targets(panel: &Panel) -> [Rect; 5] {
        let right = panel.width - INSET - SIZE;
        let bottom = panel.height - INSET - SIZE;
        [
            Rect::new(INSET, INSET, SIZE, SIZE),
            Rect::new(right, INSET, SIZE, SIZE),
            Rect::new(right, bottom, SIZE, SIZE),
            Rect::new(INSET, bottom, SIZE, SIZE),
            Rect::new(468, 468, SIZE, SIZE),
        ]
    }

    /// Paper with an ink square per target, a row of paper dots in it: one for the first, five for the last.
    pub fn frame(panel: &Panel) -> Frame {
        let mut f = Frame::new(*panel);
        let paper = panel.levels - 1;
        for (n, r) in targets(panel).iter().enumerate() {
            for y in r.y..r.bottom() {
                f.row_mut(y)[usize::from(r.x)..usize::from(r.right())].fill(0);
            }
            let dots = n as u16 + 1;
            let x0 = r.x + (SIZE - (dots * PITCH - (PITCH - DOT))) / 2;
            let y0 = r.y + (SIZE - DOT) / 2;
            for d in 0..dots {
                let x = usize::from(x0 + d * PITCH);
                for y in y0..y0 + DOT {
                    f.row_mut(y)[x..x + usize::from(DOT)].fill(paper);
                }
            }
        }
        f
    }

    pub struct Fit {
        pub map: TouchMap,
        pub worst: u16,
        pub offset: (i16, i16),
    }

    /// The map that puts the five ordered taps nearest their targets' centres.
    pub fn fit(panel: &Panel, taps: &[(u16, u16); 5]) -> Fit {
        let centres = targets(panel).map(|r| (r.x + r.w / 2, r.y + r.h / 2));
        let mut best: Option<(f64, Fit)> = None;
        for i in 0..8u8 {
            let map = TouchMap {
                swap: i & 1 != 0,
                mirror_x: i & 2 != 0,
                mirror_y: i & 4 != 0,
            };
            // Per tap: how far it landed from the centre, as (dx, dy).
            let miss: Vec<Option<(f64, f64)>> = taps
                .iter()
                .zip(&centres)
                .map(|(&t, c)| {
                    let (x, y) = map.to_screen(panel, t)?;
                    Some((f64::from(x) - f64::from(c.0), f64::from(y) - f64::from(c.1)))
                })
                .collect();
            let dist = |m: &Option<(f64, f64)>| m.map_or(f64::from(u16::MAX), |(x, y)| x.hypot(y));
            let total: f64 = miss.iter().map(|m| dist(m).powi(2)).sum();
            if best.as_ref().is_some_and(|(b, _)| *b <= total) {
                continue;
            }
            let worst = miss.iter().map(dist).fold(0.0, f64::max).ceil() as u16;
            let mean = |f: fn(&(f64, f64)) -> f64| {
                miss.iter().flatten().map(f).sum::<f64>() / miss.len() as f64
            };
            let offset = (mean(|m| m.0).round() as i16, mean(|m| m.1).round() as i16);
            best = Some((total, Fit { map, worst, offset }));
        }
        best.map(|(_, f)| f).expect("eight maps were tried")
    }
}

#[cfg(test)]
mod tests {
    use super::calibration::*;
    use super::*;
    use crate::E1003;

    const IDENTITY: TouchMap = E1003.touch;

    fn map(i: u8) -> TouchMap {
        TouchMap {
            swap: i & 1 != 0,
            mirror_x: i & 2 != 0,
            mirror_y: i & 4 != 0,
        }
    }

    fn centre(r: crate::Rect) -> (u16, u16) {
        (r.x + r.w / 2, r.y + r.h / 2)
    }

    #[test]
    fn the_e1003_board_is_what_the_spike_measured() {
        assert_eq!(
            (
                E1003.align_x,
                E1003.mirror_x,
                E1003.vcom_mv,
                E1003.fast_celsius
            ),
            (16, true, 1400, 45)
        );
        assert_eq!(E1003.touch, map(0));
    }

    #[test]
    fn a_touch_map_swaps_and_mirrors() {
        let p = E1003;
        assert_eq!(IDENTITY.to_screen(&p, (10, 20)), Some((10, 20)));
        let m = TouchMap {
            swap: true,
            ..IDENTITY
        };
        assert_eq!(m.to_screen(&p, (10, 20)), Some((20, 10)));
        let m = TouchMap {
            mirror_x: true,
            ..IDENTITY
        };
        assert_eq!(m.to_screen(&p, (10, 20)), Some((1861, 20)));
        let m = TouchMap {
            mirror_y: true,
            ..IDENTITY
        };
        assert_eq!(m.to_screen(&p, (10, 20)), Some((10, 1383)));
        let m = TouchMap {
            swap: true,
            mirror_x: true,
            mirror_y: true,
        };
        assert_eq!(m.to_screen(&p, (10, 20)), Some((1851, 1393)));
    }

    #[test]
    fn a_report_off_the_screen_maps_to_nothing() {
        let p = E1003;
        assert_eq!(IDENTITY.to_screen(&p, (1872, 0)), None);
        assert_eq!(IDENTITY.to_screen(&p, (0, 1404)), None);
        assert_eq!(IDENTITY.to_screen(&p, (1871, 1403)), Some((1871, 1403)));
        let m = TouchMap {
            swap: true,
            ..IDENTITY
        };
        assert_eq!(m.to_screen(&p, (1871, 0)), None);
    }

    #[test]
    fn targets_sit_108_in_and_the_fifth_is_off_centre() {
        let t = targets(&E1003);
        assert!(t.iter().all(|r| (r.w, r.h) == (72, 72)));
        assert_eq!((t[0].x, t[0].y), (108, 108));
        assert_eq!((t[1].right(), t[1].y), (1872 - 108, 108));
        assert_eq!((t[2].right(), t[2].bottom()), (1872 - 108, 1404 - 108));
        assert_eq!((t[3].x, t[3].bottom()), (108, 1404 - 108));
        assert_eq!((t[4].x, t[4].y), (468, 468));
        // Swapping alone keeps a point on the diagonal; the mirrors move it.
        for i in (0..8).filter(|i| i & 6 != 0) {
            let c = centre(t[4]);
            let back = map(i).to_screen(&E1003, c);
            assert_ne!(back, Some(c), "map {i} fixes the fifth target");
        }
    }

    #[test]
    fn the_calibration_frame_is_black_and_white_and_numbers_its_targets() {
        let f = frame(&E1003);
        assert!(f.levels.iter().all(|&l| l == 0 || l == 15));
        let w = usize::from(E1003.width);
        for (n, r) in targets(&E1003).iter().enumerate() {
            let at = |x: u16, y: u16| f.levels[usize::from(y) * w + usize::from(x)];
            assert_eq!(at(r.x, r.y), 0);
            let mut dots = 0;
            for y in r.y..r.bottom() {
                let mut prev = 0;
                let mut runs = 0;
                for x in r.x..r.right() {
                    let l = at(x, y);
                    runs += u32::from(l == 15 && prev == 0);
                    prev = l;
                }
                dots = dots.max(runs);
            }
            assert_eq!(dots, n as u32 + 1);
        }
    }

    #[test]
    fn fit_finds_each_of_the_eight_maps() {
        let p = E1003;
        for i in 0..8 {
            let m = map(i);
            let t = targets(&p);
            // The maps are their own inverses applied the other way round.
            let taps = t.map(|r| {
                let (x, y) = centre(r);
                let x = if m.mirror_x { p.width - 1 - x } else { x };
                let y = if m.mirror_y { p.height - 1 - y } else { y };
                if m.swap { (y, x) } else { (x, y) }
            });
            let fit = fit(&p, &taps);
            assert_eq!(fit.map, m, "map {i}");
            assert_eq!((fit.worst, fit.offset), (0, (0, 0)), "map {i}");
        }
    }

    #[test]
    fn fit_says_how_far_off_the_taps_were() {
        let taps = targets(&E1003).map(|r| {
            let (x, y) = centre(r);
            (x + 10, y - 6)
        });
        let fit = fit(&E1003, &taps);
        assert_eq!(fit.map, IDENTITY);
        assert_eq!(fit.offset, (10, -6));
        assert_eq!(fit.worst, 12);
    }

    #[test]
    fn the_spike_taps_pick_the_identity_map() {
        // Tapped top-left, bottom-left, centre, top-right, bottom-right; in target order.
        let taps = [(111, 89), (1806, 64), (1787, 1378), (105, 1346), (999, 751)];
        let fit = fit(&E1003, &taps);
        assert_eq!(fit.map, IDENTITY);
        assert!(fit.worst < 600, "{}", fit.worst);
    }
}
