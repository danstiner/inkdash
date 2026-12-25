use std::collections::VecDeque;
use std::time::Duration;

use crate::{Frame, Panel, Rect, Update, Waveform, ends_grey};

/// What the panel's controller can do. `show` returns at once; `busy` says the waveform runs.
pub trait Controller {
    type Error;
    fn now(&self) -> Duration;
    /// Whether a waveform runs. A controller that is not available (powered down, say) says no,
    /// which is not proof that an update it was sent has finished: a caller that has to know
    /// that must finish its updates (`Runner::settled`) before the controller goes away.
    fn busy(&mut self) -> bool;
    /// Blocks until the waveform has run.
    fn wait(&mut self) -> Result<(), Self::Error>;
    /// `words` are packed as `Frame`'s are and cover `source`, which holds `area`.
    fn load(&mut self, area: Rect, source: Rect, words: &[u16]) -> Result<(), Self::Error>;
    /// `load`, for a control's look: a press or release shows it later, not at once.
    fn load_look(&mut self, area: Rect, source: Rect, words: &[u16]) -> Result<(), Self::Error> {
        self.load(area, source, words)
    }
    fn show(&mut self, area: Rect, waveform: Waveform) -> Result<(), Self::Error>;
    fn fast_table(&mut self, on: bool) -> Result<(), Self::Error>;

    /// Runs `draw`, which draws a page turn into the kept frame. Its `rows` closure says, as it
    /// goes, that the frame's first `ready` rows are final (in order, and once the turn is sure
    /// to be sent whole): a controller that can do so sends them to its memory meanwhile, and has
    /// sent every one when `ready` is the screen's height. Returns what `draw` did, and whether
    /// the whole screen is in the controller's memory, as `load` of it would leave it; if not,
    /// nothing was changed there that a later `load` of the screen does not redo.
    ///
    /// A controller that is busy, or that cannot, runs `draw` and says no.
    fn stream<R>(&mut self, draw: impl FnOnce(&mut dyn FnMut(&[u16], u16)) -> R) -> (R, bool) {
        (draw(&mut |_, _| {}), false)
    }
}

/// The plain path: the real table, load, show, wait; GC16 once more for `clear_ghost`.
///
/// A `Controller` may leave the fast table on, so `send` switches it off first. `shown` is the
/// kept frame.
pub fn send<C: Controller>(c: &mut C, update: &Update, shown: &Frame) -> Result<(), C::Error> {
    send_loaded(c, update, shown, false)
}

/// `send`, for an update whose area `loaded` says a stream has already put in the controller's
/// memory.
pub fn send_loaded<C: Controller>(
    c: &mut C,
    update: &Update,
    shown: &Frame,
    loaded: bool,
) -> Result<(), C::Error> {
    c.wait()?;
    c.fast_table(false)?;
    if !loaded {
        c.load(update.area, shown.panel.screen(), &shown.levels)?;
    }
    c.show(update.area, update.waveform)?;
    c.wait()?;
    if update.clear_ghost {
        c.show(update.area, Waveform::Gc16)?;
        c.wait()?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Load(Rect),
    Show(Rect, Waveform),
    Table(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// A command while a waveform runs.
    Busy,
    /// An area off the grid or the screen.
    OffGrid(Rect),
    /// DU asked to drive a pixel to a grey.
    GreyUnderDu(Rect),
    /// `load` got a source that doesn't hold the area, or words that aren't the source's.
    Length,
    /// GC16 on the fast table.
    GreyOnFastTable,
}

/// A touch report as `Runner::report` takes it: fingers, the first one's place, the stamp.
pub type Read = (u8, Option<(u16, u16)>, Duration);

const SEND: Duration = Duration::from_millis(13);
const SWITCH: Duration = Duration::from_millis(20);
const LOAD: Duration = Duration::from_millis(26);
/// A load goes in chunks of this many pixels: 1.2 ms each.
const CHUNK: u64 = 8192;

/// The chip's image memory and the panel, on a simulated clock.
pub struct Model {
    /// What the panel shows. It changes when `show` is sent, not when the waveform ends.
    pub panel: Frame,
    /// What the controller will drive the panel to.
    pub memory: Frame,
    /// Every command, and when it was sent.
    pub log: Vec<(Duration, Command)>,
    /// Reports to come, in order of their stamps, as an I/O thread reads them. Each moves to
    /// `read` once the clock passes its stamp.
    pub arriving: VecDeque<Read>,
    /// Reports the clock has passed, for the runner to take after the step.
    pub read: VecDeque<Read>,
    clock: Duration,
    busy_until: Duration,
    fast: bool,
    under: Vec<bool>,
}

impl Model {
    pub fn new(panel: Panel) -> Self {
        let n = usize::from(panel.width) * usize::from(panel.height);
        Self {
            panel: Frame::new(panel),
            memory: Frame::new(panel),
            log: Vec::new(),
            arriving: VecDeque::new(),
            read: VecDeque::new(),
            clock: Duration::ZERO,
            busy_until: Duration::ZERO,
            fast: false,
            under: vec![false; n],
        }
    }

    /// Lets `by` pass.
    pub fn wait(&mut self, by: Duration) {
        self.clock += by;
        self.arrive();
    }

    fn arrive(&mut self) {
        while self.arriving.front().is_some_and(|r| r.2 <= self.clock) {
            self.read.extend(self.arriving.pop_front());
        }
    }

    /// Pixels driven on the fast table and not yet on the real one.
    pub fn under_driven(&self) -> usize {
        self.under.iter().filter(|&&u| u).count()
    }

    fn check(&self, area: Rect) -> Result<(), Fault> {
        if self.clock < self.busy_until {
            return Err(Fault::Busy);
        }
        let p = &self.panel.panel;
        if area != area.aligned(p) {
            return Err(Fault::OffGrid(area));
        }
        Ok(())
    }

    /// Where each pixel of `area` is in `under`.
    fn pixels(&self, area: Rect) -> impl Iterator<Item = (u16, u16, usize)> + use<> {
        let w = usize::from(self.panel.panel.width);
        let xs = move |y: u16| (area.x..area.right()).map(move |x| (x, y));
        let all = (area.y..area.bottom()).flat_map(xs);
        all.map(move |(x, y)| (x, y, usize::from(y) * w + usize::from(x)))
    }
}

impl Controller for Model {
    type Error = Fault;

    fn now(&self) -> Duration {
        self.clock
    }

    fn busy(&mut self) -> bool {
        self.clock < self.busy_until
    }

    fn wait(&mut self) -> Result<(), Fault> {
        self.clock = self.clock.max(self.busy_until);
        self.arrive();
        Ok(())
    }

    fn load(&mut self, area: Rect, source: Rect, words: &[u16]) -> Result<(), Fault> {
        self.check(area)?;
        if !source.holds(area) || words.len() != source.words() * usize::from(source.h) {
            return Err(Fault::Length);
        }
        self.log.push((self.clock, Command::Load(area)));
        for y in area.y..area.bottom() {
            let from = self.panel.panel.words_at(source, area.x, y, area.w);
            let row = &words[from];
            self.memory.span_mut(area.x, y, area.w).copy_from_slice(row);
        }
        let px = u64::from(area.w) * u64::from(area.h);
        self.clock += LOAD;
        for chunk in (0..px).step_by(CHUNK as usize) {
            self.clock += Duration::from_nanos((px - chunk).min(CHUNK) * 150);
        }
        self.arrive();
        Ok(())
    }

    fn show(&mut self, area: Rect, waveform: Waveform) -> Result<(), Fault> {
        self.check(area)?;
        if waveform == Waveform::Gc16 && self.fast {
            return Err(Fault::GreyOnFastTable);
        }
        let tops = Panel::flat(self.panel.panel.levels - 1);
        let rows = area.y..area.bottom();
        if waveform == Waveform::Du {
            let grey = rows.clone().any(|y| {
                let memory = self.memory.span(area.x, y, area.w).iter();
                let mut pairs = memory.zip(self.panel.span(area.x, y, area.w));
                pairs.any(|(m, p)| ends_grey(m ^ p, *m, tops) != 0)
            });
            if grey {
                return Err(Fault::GreyUnderDu(area));
            }
        }
        self.log.push((self.clock, Command::Show(area, waveform)));
        for (x, y, i) in self.pixels(area) {
            if waveform == Waveform::Gc16 || self.memory.level(x, y) != self.panel.level(x, y) {
                self.under[i] = self.fast;
            }
        }
        // DU drives only the pixels that differ, which is every pixel a copy changes.
        for y in rows {
            let memory = self.memory.span(area.x, y, area.w);
            self.panel
                .span_mut(area.x, y, area.w)
                .copy_from_slice(memory);
        }
        self.clock += SEND;
        self.arrive();
        let ms = match (waveform, self.fast) {
            (Waveform::Gc16, _) => 590,
            (Waveform::Du, false) => 330,
            (Waveform::Du, true) => 175,
        };
        self.busy_until = self.clock + Duration::from_millis(ms);
        Ok(())
    }

    fn stream<R>(&mut self, draw: impl FnOnce(&mut dyn FnMut(&[u16], u16)) -> R) -> (R, bool) {
        if self.check(Rect::new(0, 0, 0, 0)).is_err() {
            return (draw(&mut |_, _| {}), false);
        }
        let screen = self.panel.panel.screen();
        let mut rows = 0;
        let sent = draw(&mut |frame, ready| {
            if rows == 0 {
                self.log.push((self.clock, Command::Load(screen)));
            }
            for y in rows..ready {
                let from = self.panel.panel.words_at(screen, 0, y, screen.w);
                self.memory
                    .span_mut(0, y, screen.w)
                    .copy_from_slice(&frame[from]);
            }
            rows = rows.max(ready);
        });
        if rows != screen.h {
            return (sent, false);
        }
        let px = u64::from(screen.w) * u64::from(screen.h);
        self.clock += LOAD;
        for chunk in (0..px).step_by(CHUNK as usize) {
            self.clock += Duration::from_nanos((px - chunk).min(CHUNK) * 150);
        }
        self.arrive();
        (sent, true)
    }

    fn fast_table(&mut self, on: bool) -> Result<(), Fault> {
        self.check(Rect::new(0, 0, 0, 0))?;
        if self.fast == on {
            return Ok(());
        }
        self.log.push((self.clock, Command::Table(on)));
        self.fast = on;
        self.clock += SWITCH;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::E1003;

    const A: Rect = Rect::new(16, 8, 32, 4);

    fn px(area: Rect, level: u8) -> Vec<u16> {
        E1003.pack(
            area.w,
            &vec![level; usize::from(area.w) * usize::from(area.h)],
        )
    }

    fn at(m: &Model, x: u16, y: u16) -> (u8, u8) {
        (m.memory.level(x, y), m.panel.level(x, y))
    }

    fn settle(m: &mut Model) {
        m.wait(Duration::from_secs(1));
    }

    #[test]
    fn a_load_changes_memory_not_the_panel() {
        let mut m = Model::new(E1003);
        m.load(A, A, &px(A, 0)).unwrap();
        assert_eq!(at(&m, 20, 9), (0, 15));
        assert_eq!(at(&m, 50, 9), (15, 15));
    }

    #[test]
    fn du_drives_only_pixels_that_differ() {
        let mut m = Model::new(E1003);
        m.load(A, A, &px(A, 15)).unwrap();
        let mut one = vec![15; usize::from(A.w) * usize::from(A.h)];
        one[0] = 0;
        m.load(A, A, &E1003.pack(A.w, &one)).unwrap();
        m.show(A, Waveform::Du).unwrap();
        assert_eq!(at(&m, 16, 8), (0, 0));
        assert_eq!(at(&m, 17, 8), (15, 15));
    }

    #[test]
    fn du_asked_for_a_grey_is_a_fault() {
        let mut m = Model::new(E1003);
        m.load(A, A, &px(A, 7)).unwrap();
        assert_eq!(m.show(A, Waveform::Du), Err(Fault::GreyUnderDu(A)));
        assert_eq!(at(&m, 16, 8), (7, 15));
        // A grey already on the panel is not driven.
        m.show(A, Waveform::Gc16).unwrap();
        settle(&mut m);
        assert_eq!(m.show(A, Waveform::Du), Ok(()));
    }

    #[test]
    fn gc16_drives_the_whole_area_and_never_on_the_fast_table() {
        let mut m = Model::new(E1003);
        m.load(A, A, &px(A, 7)).unwrap();
        m.show(A, Waveform::Gc16).unwrap();
        assert_eq!(at(&m, 47, 11), (7, 7));
        settle(&mut m);
        m.fast_table(true).unwrap();
        assert_eq!(m.show(A, Waveform::Gc16), Err(Fault::GreyOnFastTable));
    }

    #[test]
    fn a_command_during_a_waveform_is_a_fault() {
        let mut m = Model::new(E1003);
        m.show(A, Waveform::Gc16).unwrap();
        assert_eq!(m.load(A, A, &px(A, 0)), Err(Fault::Busy));
        assert_eq!(m.fast_table(true), Err(Fault::Busy));
        assert_eq!(m.show(A, Waveform::Du), Err(Fault::Busy));
        assert!(m.busy());
        Controller::wait(&mut m).unwrap();
        assert!(!m.busy());
        assert_eq!(m.fast_table(true), Ok(()));
    }

    #[test]
    fn an_area_off_the_grid_is_a_fault() {
        let mut m = Model::new(E1003);
        for r in [
            Rect::new(2, 0, 32, 4),
            Rect::new(16, 0, 18, 4),
            Rect::new(1860, 0, 16, 4),
            Rect::new(0, 1400, 16, 8),
        ] {
            assert_eq!(m.load(r, r, &px(r, 0)), Err(Fault::OffGrid(r)));
            assert_eq!(m.show(r, Waveform::Du), Err(Fault::OffGrid(r)));
        }
        assert!(m.log.is_empty());
    }

    #[test]
    fn the_fast_table_is_shorter_and_leaves_pixels_under_driven() {
        let ms = Duration::from_millis;
        let mut m = Model::new(E1003);
        m.load(A, A, &px(A, 0)).unwrap();
        let t = m.now();
        assert_eq!(t, ms(26) + Duration::from_nanos(128 * 150));
        m.show(A, Waveform::Du).unwrap();
        assert_eq!(m.now(), t + ms(13));
        Controller::wait(&mut m).unwrap();
        assert_eq!(m.now(), t + ms(13 + 330));
        assert_eq!(m.under_driven(), 0);

        m.fast_table(true).unwrap();
        assert_eq!(m.now(), t + ms(13 + 330 + 20));
        m.load(A, A, &px(A, 15)).unwrap();
        let t = m.now();
        m.show(A, Waveform::Du).unwrap();
        Controller::wait(&mut m).unwrap();
        assert_eq!(m.now(), t + ms(13 + 175));
        assert_eq!(m.under_driven(), 128);

        m.fast_table(false).unwrap();
        m.load(A, A, &px(A, 0)).unwrap();
        m.show(A, Waveform::Du).unwrap();
        assert_eq!(m.under_driven(), 0);
        assert!(matches!(m.log[0], (_, Command::Load(_))));
    }

    #[test]
    fn a_real_table_du_skips_unchanged_pixels_and_gc16_clears_under_driven() {
        let mut m = Model::new(E1003);
        m.fast_table(true).unwrap();
        m.load(A, A, &px(A, 0)).unwrap();
        m.show(A, Waveform::Du).unwrap();
        Controller::wait(&mut m).unwrap();
        assert_eq!(m.under_driven(), 128);
        // Memory equals the panel: the real table drives nothing.
        m.fast_table(false).unwrap();
        m.show(A, Waveform::Du).unwrap();
        Controller::wait(&mut m).unwrap();
        assert_eq!(m.under_driven(), 128);
        m.show(A, Waveform::Gc16).unwrap();
        assert_eq!(m.under_driven(), 0);
    }

    #[test]
    fn a_table_already_set_is_free_and_a_wrong_length_is_a_fault() {
        let mut m = Model::new(E1003);
        m.fast_table(false).unwrap();
        assert_eq!((m.now(), m.log.len()), (Duration::ZERO, 0));
        assert_eq!(m.load(A, A, &px(A, 0)[1..]), Err(Fault::Length));
        assert!(m.log.is_empty());
    }

    #[test]
    fn an_area_loads_out_of_a_wider_source_and_only_from_one_that_holds_it() {
        let mut m = Model::new(E1003);
        let all = E1003.screen();
        let mut frame = px(all, 3);
        let row = E1003.words_at(all, A.x, A.y + 1, A.w);
        frame[row].fill(0x7777);
        m.load(A, all, &frame).unwrap();
        let rows: Vec<u8> = (A.y..A.bottom()).map(|y| m.memory.level(A.x, y)).collect();
        assert_eq!(rows, [3, 7, 3, 3]);
        assert_eq!(m.memory.level(A.x - 1, A.y), 15);
        let beside = Rect::new(A.right(), A.y, 16, 4);
        assert_eq!(m.load(A, beside, &px(beside, 0)), Err(Fault::Length));
    }

    #[test]
    fn a_whole_frame_load_takes_about_four_tenths_of_a_second() {
        let mut m = Model::new(E1003);
        let all = E1003.screen();
        m.load(all, all, &px(all, 0)).unwrap();
        let ms = m.now().as_millis();
        assert!((415..430).contains(&ms), "{ms}");
    }

    #[test]
    fn send_shows_an_update_and_clears_a_ghost_with_a_second_gc16() {
        let mut m = Model::new(E1003);
        let mut u = Update {
            area: A,
            waveform: Waveform::Du,
            clear_ghost: false,
        };
        let mut kept = Frame::new(E1003);
        kept.fill(A, 0);
        send(&mut m, &u, &kept).unwrap();
        assert_eq!(at(&m, 20, 9), (0, 0));
        assert!(!m.busy());
        assert_eq!(m.log.len(), 2);
        let shows = |m: &Model| {
            m.log
                .iter()
                .filter(|(_, c)| matches!(c, Command::Show(..)))
                .count()
        };
        assert_eq!(shows(&m), 1);
        u.clear_ghost = true;
        kept.fill(A, 15);
        send(&mut m, &u, &kept).unwrap();
        assert_eq!(shows(&m), 3);
        assert!(matches!(
            m.log.last(),
            Some((_, Command::Show(_, Waveform::Gc16)))
        ));
        assert_eq!(at(&m, 20, 9), (15, 15));
    }
}
