//! The areas of the panel shown with DU since they last had a GC16: DU leaves greys light and
//! ghosts behind, and only a GC16 settles them.

use crate::{Panel, Rect};

/// Areas kept at once. Past it, `DuAreas::whole` says the whole screen may hold DU.
pub const MAX_DU_AREAS: usize = 32;

/// A capped list of areas, made at start with room for `MAX_DU_AREAS`.
pub struct DuAreas {
    screen: Rect,
    areas: Vec<Rect>,
    whole: bool,
}

/// Whether `a` and `b` overlap or share an edge.
fn adjoin(a: &Rect, b: &Rect) -> bool {
    a.x <= b.right() && b.x <= a.right() && a.y <= b.bottom() && b.y <= a.bottom()
}

/// Joins `areas` in place: every area that meets a rect of `join` becomes one with the others
/// that meet it, and then any that overlap or touch are one. Two updates cost two flashes, so
/// the caller names what belongs on one.
pub(crate) fn merge_through(areas: &mut Vec<Rect>, join: &[Rect]) {
    for j in join {
        let Some(first) = areas.iter().position(|a| a.intersects(j)) else {
            continue;
        };
        let mut joined = areas.swap_remove(first);
        let mut i = 0;
        while i < areas.len() {
            if areas[i].intersects(j) {
                joined = joined.union(&areas.swap_remove(i));
            } else {
                i += 1;
            }
        }
        areas.push(joined);
    }
    while let Some((i, j)) = (0..areas.len())
        .flat_map(|i| (i + 1..areas.len()).map(move |j| (i, j)))
        .find(|&(i, j)| adjoin(&areas[i], &areas[j]))
    {
        areas[i] = areas[i].union(&areas[j]);
        areas.swap_remove(j);
    }
}

impl DuAreas {
    pub fn new(panel: &Panel) -> Self {
        Self {
            screen: panel.screen(),
            areas: Vec::with_capacity(MAX_DU_AREAS),
            whole: false,
        }
    }

    /// The areas shown with DU since their last GC16. Neighbouring or overlapping ones are one
    /// area, their union, so it may hold pixels that never had DU; `whole` overrides the list.
    pub fn areas(&self) -> &[Rect] {
        &self.areas
    }

    /// More areas had DU than the list holds: the whole screen may.
    pub fn whole(&self) -> bool {
        self.whole
    }

    /// `area` was shown with DU.
    pub fn du(&mut self, area: Rect) {
        if self.whole || area.w == 0 || area.h == 0 {
            return;
        }
        let mut area = area;
        while let Some(i) = self.areas.iter().position(|a| adjoin(a, &area)) {
            area = area.union(&self.areas.swap_remove(i));
        }
        if self.areas.len() == MAX_DU_AREAS {
            self.whole = true;
        } else {
            self.areas.push(area);
        }
    }

    /// `area` was shown with GC16: each area it holds is settled, and the whole screen is.
    pub fn gc16(&mut self, area: Rect) {
        if area.holds(self.screen) {
            self.areas.clear();
            self.whole = false;
        } else {
            self.areas.retain(|a| !area.holds(*a));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::E1003;

    fn some() -> DuAreas {
        DuAreas::new(&E1003)
    }

    #[test]
    fn areas_that_meet_a_join_rect_become_one() {
        let mut v = vec![
            Rect::new(0, 0, 100, 50),
            Rect::new(300, 0, 60, 50),
            Rect::new(900, 0, 10, 10),
        ];
        // Far apart, but the rect spans both.
        merge_through(&mut v, &[Rect::new(50, 0, 300, 20)]);
        v.sort_by_key(|r| r.x);
        assert_eq!(v, [Rect::new(0, 0, 360, 50), Rect::new(900, 0, 10, 10)]);
        // A rect that meets one area, or none, joins nothing; touching areas still merge.
        let mut v = vec![Rect::new(0, 0, 100, 50), Rect::new(300, 0, 60, 50)];
        merge_through(
            &mut v,
            &[Rect::new(50, 0, 100, 20), Rect::new(600, 0, 5, 5)],
        );
        assert_eq!(v.len(), 2);
        let mut v = vec![Rect::new(0, 0, 100, 50), Rect::new(100, 0, 60, 50)];
        merge_through(&mut v, &[]);
        assert_eq!(v, [Rect::new(0, 0, 160, 50)]);
    }

    #[test]
    fn overlapping_and_neighbouring_areas_merge() {
        let mut d = some();
        d.du(Rect::new(0, 0, 100, 50));
        d.du(Rect::new(500, 500, 40, 40));
        d.du(Rect::new(60, 20, 100, 50));
        d.du(Rect::new(160, 0, 20, 20));
        assert_eq!(d.areas().len(), 2);
        assert!(d.areas().contains(&Rect::new(0, 0, 180, 70)));
        // A bridge joins what is left.
        d.du(Rect::new(100, 60, 410, 450));
        assert_eq!(d.areas(), &[Rect::new(0, 0, 540, 540)]);
        d.du(Rect::new(700, 700, 0, 5));
        assert_eq!(d.areas().len(), 1);
    }

    #[test]
    fn past_the_cap_the_whole_screen_is_flagged_and_nothing_is_dropped() {
        let mut d = some();
        let room = d.areas.capacity();
        for n in 0..MAX_DU_AREAS as u16 {
            d.du(Rect::new(n * 50, 0, 20, 20));
        }
        assert_eq!((d.areas().len(), d.whole()), (MAX_DU_AREAS, false));
        // One that merges still fits, and leaves room.
        d.du(Rect::new(20, 0, 30, 20));
        assert_eq!((d.areas().len(), d.whole()), (MAX_DU_AREAS - 1, false));
        d.du(Rect::new(0, 100, 20, 20));
        assert_eq!((d.areas().len(), d.whole()), (MAX_DU_AREAS, false));
        let kept = d.areas().to_vec();
        d.du(Rect::new(0, 200, 20, 20));
        assert!(d.whole());
        assert_eq!(d.areas(), kept);
        assert_eq!(d.areas.capacity(), room);
    }

    #[test]
    fn a_gc16_settles_the_areas_it_holds_and_a_whole_one_all() {
        let mut d = some();
        d.du(Rect::new(0, 0, 100, 50));
        d.du(Rect::new(500, 500, 40, 40));
        // A part of an area settles nothing: the area stays whole.
        d.gc16(Rect::new(0, 0, 50, 50));
        assert_eq!(d.areas().len(), 2);
        d.gc16(Rect::new(0, 0, 120, 60));
        assert_eq!(d.areas(), &[Rect::new(500, 500, 40, 40)]);
        for n in 0..=MAX_DU_AREAS as u16 {
            d.du(Rect::new(n * 50, 700, 20, 20));
        }
        assert!(d.whole());
        d.gc16(Rect::new(0, 0, 900, 900));
        assert!(d.whole());
        d.gc16(E1003.screen());
        assert_eq!((d.areas().len(), d.whole()), (0, false));
    }
}
