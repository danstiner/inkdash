use crate::Rect;

/// The most areas a list holds before it merges them.
pub const AREAS: usize = 16;

/// Areas in a list made once, of `AREAS` places, that never grows: when it is full, what it
/// holds and the next area become the one rect that holds them all.
pub struct AreaList(Vec<Rect>);

impl Default for AreaList {
    fn default() -> Self {
        Self(Vec::with_capacity(AREAS))
    }
}

impl AreaList {
    pub fn push(&mut self, area: Rect) {
        if self.0.len() == AREAS {
            let all = self.0.iter().fold(area, |all, r| all.union(r));
            self.0.clear();
            self.0.push(all);
        } else {
            self.0.push(area);
        }
    }

    /// Adds `area` unless an area there holds it already.
    pub fn note(&mut self, area: Rect) {
        if !self.0.iter().any(|held| held.holds(area)) {
            self.push(area);
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn as_slice(&self) -> &[Rect] {
        &self.0
    }

    /// Merges every area that intersects another, so none is drawn or sent twice.
    pub fn merge(&mut self) {
        let list = &mut self.0;
        while let Some((i, j)) = (0..list.len())
            .flat_map(|i| (i + 1..list.len()).map(move |j| (i, j)))
            .find(|&(i, j)| list[i].intersects(&list[j]))
        {
            list[i] = list[i].union(&list[j]);
            list.swap_remove(j);
        }
    }
}
