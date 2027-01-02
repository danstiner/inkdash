//! Which widget each slot of the overview layout draws: what the state puts there, as far as
//! the slot can draw it.

use protocol::calendar::Calendar;
use protocol::weather::Forecast;
use protocol::{
    Action, Actions, Clock, DashState, LayoutId, Showcase, Thermostat, TodoList, Widget,
};

use render::Rect;
use slint::ComponentHandle;

use crate::{App, Grid, WidgetKind};

/// The slots of the overview layout (`protocol::overview`).
pub const SLOTS: usize = 9;

/// What each slot draws, and the kinds a slot was given that it cannot draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// The widget each slot draws; `None` draws nothing.
    pub widgets: [WidgetKind; SLOTS],
    /// The kind the state put in each slot that cannot draw it, which leaves the slot empty.
    pub refused: [Option<WidgetKind>; SLOTS],
    /// The layout the state asks for when it is not the overview. This build knows only the
    /// overview's slot numbers, so every slot is then empty.
    pub unknown: Option<LayoutId>,
}

impl Layout {
    /// The layout of a device that has seen no state.
    pub const FRESH: Layout = {
        use WidgetKind::{Clock, None as N, Weather};
        Layout {
            widgets: [Clock, Weather, N, N, N, N, N, N, N],
            refused: [None; SLOTS],
            unknown: None,
        }
    };

    /// The layout `state` asks for: the fresh layout before a state. A slot the state leaves
    /// out and a kind this build does not know are empty, and so is every slot of a layout
    /// other than the overview.
    pub fn of(state: Option<&DashState<'_>>) -> Layout {
        let Some(state) = state else {
            return Layout::FRESH;
        };
        let mut layout = Layout {
            widgets: [WidgetKind::None; SLOTS],
            refused: [None; SLOTS],
            unknown: (state.layout != LayoutId::OVERVIEW).then_some(state.layout),
        };
        for (slot, widget) in placed(state).iter().enumerate() {
            let kind = widget.as_ref().map_or(WidgetKind::None, kind_of);
            if kind == WidgetKind::None {
                continue;
            }
            if can_draw(slot, kind) {
                layout.widgets[slot] = kind;
            } else {
                layout.refused[slot] = Some(kind);
            }
        }
        layout
    }

    /// Whether a clock is drawn in some slot.
    pub fn has_clock(&self) -> bool {
        self.widgets.contains(&WidgetKind::Clock)
    }

    /// Whether a weather widget is drawn in some slot.
    pub fn has_weather(&self) -> bool {
        self.widgets.contains(&WidgetKind::Weather)
    }

    /// Whether the timers are drawn in some slot.
    pub fn has_timers(&self) -> bool {
        self.widgets.contains(&WidgetKind::Timers)
    }
}

/// The kinds each slot can draw, by the slot's number. A new kind is listed in the slots that
/// draw it.
const CAN_DRAW: [&[WidgetKind]; SLOTS] = {
    use WidgetKind::{
        Actions, Calendar as Cal, Clock, Showcase, Thermostat, Timers, Todo, Weather,
    };
    [
        &[Clock],
        &[Weather],
        &[Cal, Todo, Timers, Showcase],
        &[Cal, Todo, Timers, Showcase],
        &[Cal, Todo, Timers, Showcase],
        &[Cal, Actions, Thermostat],
        &[Cal, Actions, Thermostat],
        &[Cal, Actions, Thermostat],
        &[Cal, Actions, Thermostat],
    ]
};

/// Whether `slot` can draw `kind`.
pub fn can_draw(slot: usize, kind: WidgetKind) -> bool {
    CAN_DRAW
        .get(slot)
        .is_some_and(|kinds| kinds.contains(&kind))
}

/// The clock widget in the first slot that holds one and can draw it.
pub fn clock<'a>(state: &DashState<'a>) -> Option<Clock<'a>> {
    first_drawn(state, |widget| match widget {
        Widget::Clock(clock) => Some(clock),
        _ => None,
    })
}

/// The forecast in the first slot that holds a weather widget and can draw it.
pub fn weather(state: &DashState<'_>) -> Option<Forecast> {
    first_drawn(state, |widget| match widget {
        Widget::Weather(forecast) => Some(forecast),
        _ => None,
    })
}

/// The calendar in `slot`, when the state puts one there and the slot can draw it.
pub fn calendar<'a>(state: &DashState<'a>, slot: usize) -> Option<Calendar<'a>> {
    match drawn(state, slot)? {
        Widget::Calendar(calendar) => Some(calendar),
        _ => None,
    }
}

/// The buttons of the actions widget in `slot`, when the state puts one there and the slot can
/// draw it.
pub fn actions<'a>(state: &DashState<'a>, slot: usize) -> Option<Actions<'a>> {
    match drawn(state, slot)? {
        Widget::Actions(buttons) => Some(buttons),
        _ => None,
    }
}

/// The buttons of `actions` that this build draws, left to right.
pub fn buttons<'a>(actions: &Actions<'a>) -> impl Iterator<Item = Action<'a>> + use<'a> {
    actions.iter().filter(|a| *a != Action::Unknown)
}

/// The to-do list in the first slot that holds one and can draw it: the screen shows one list.
pub fn todo<'a>(state: &DashState<'a>) -> Option<TodoList<'a>> {
    first_drawn(state, |widget| match widget {
        Widget::Todo(list) => Some(list),
        _ => None,
    })
}

/// The showcase in the first slot that holds one and can draw it, with that slot: the screen
/// shows one.
pub fn showcase<'a>(state: &DashState<'a>) -> Option<(usize, Showcase<'a>)> {
    let mut slots = placed(state).into_iter().enumerate();
    slots.find_map(|(slot, widget)| match widget? {
        Widget::Showcase(showcase) if can_draw(slot, WidgetKind::Showcase) => {
            Some((slot, showcase))
        }
        _ => None,
    })
}

/// The thermostat in the first slot that holds one and can draw it.
pub fn thermostat<'a>(state: &DashState<'a>) -> Option<Thermostat<'a>> {
    first_drawn(state, |widget| match widget {
        Widget::Thermostat(card) => Some(card),
        _ => None,
    })
}

/// The box of `slot` on the screen: two at the top, three in the middle, four at the bottom.
pub fn rect(app: &App, slot: usize) -> Rect {
    let g = app.global::<Grid>();
    let (column, span, y, height) = match slot as i32 {
        0 => (0, 8, g.get_top_y(), g.get_top_height()),
        1 => (8, 4, g.get_top_y(), g.get_top_height()),
        s @ 2..=4 => (4 * (s - 2), 4, g.get_middle_y(), g.get_middle_height()),
        s => (3 * (s - 5), 3, g.get_bottom_y(), g.get_bottom_height()),
    };
    Rect::new(
        g.invoke_left(column) as u16,
        y as u16,
        g.invoke_span(span) as u16,
        height as u16,
    )
}

/// The widget in `slot`, when the slot can draw its kind.
fn drawn<'a>(state: &DashState<'a>, slot: usize) -> Option<Widget<'a>> {
    let widget = placed(state).get(slot).copied().flatten()?;
    can_draw(slot, kind_of(&widget)).then_some(widget)
}

/// What `pick` takes from the first slot whose widget it takes and whose slot can draw it.
fn first_drawn<'a, T>(state: &DashState<'a>, pick: impl Fn(Widget<'a>) -> Option<T>) -> Option<T> {
    let mut slots = placed(state).into_iter().enumerate();
    slots.find_map(|(slot, widget)| {
        let widget = widget?;
        pick(widget).filter(|_| can_draw(slot, kind_of(&widget)))
    })
}

/// The widget in each slot: the last one, when the state fills a slot twice. Ids beyond the
/// layout are left out, and a layout other than the overview places nothing.
fn placed<'a>(state: &DashState<'a>) -> [Option<Widget<'a>>; SLOTS] {
    let mut placed = [None; SLOTS];
    if state.layout != LayoutId::OVERVIEW {
        return placed;
    }
    for slot in state.slots.iter() {
        if let Some(held) = placed.get_mut(usize::from(slot.id.0)) {
            *held = Some(slot.widget);
        }
    }
    placed
}

fn kind_of(widget: &Widget<'_>) -> WidgetKind {
    match widget {
        Widget::Clock(_) => WidgetKind::Clock,
        Widget::Weather(_) => WidgetKind::Weather,
        Widget::Calendar(_) => WidgetKind::Calendar,
        Widget::Actions(_) => WidgetKind::Actions,
        Widget::Todo(_) => WidgetKind::Todo,
        Widget::Timers => WidgetKind::Timers,
        Widget::Showcase(_) => WidgetKind::Showcase,
        Widget::Thermostat(_) => WidgetKind::Thermostat,
        // A kind this build does not draw leaves its slot empty.
        Widget::Unknown => WidgetKind::None,
    }
}

#[cfg(test)]
mod tests {
    use protocol::overview::{BOTTOM_4, MIDDLE_1, MIDDLE_2, TOP_1, TOP_2};
    use protocol::{Slot, SlotId};

    use super::*;
    use crate::dashboard::sample_state;

    fn with(widgets: &[(SlotId, Widget<'static>)]) -> DashState<'static> {
        let mut state = sample_state();
        let slots: Vec<_> = widgets
            .iter()
            .map(|&(id, widget)| Slot { id, widget })
            .collect();
        state.slots = slots.into();
        state
    }

    fn sample_widgets() -> (Widget<'static>, Widget<'static>) {
        let state = sample_state();
        let mut slots = state.slots.iter();
        (slots.next().unwrap().widget, slots.next().unwrap().widget)
    }

    #[test]
    fn no_state_is_the_fresh_layout() {
        assert_eq!(Layout::of(None), Layout::FRESH);
    }

    #[test]
    fn a_slot_draws_what_the_state_puts_in_it() {
        let (clock, weather) = sample_widgets();
        let layout = Layout::of(Some(&with(&[(TOP_1, clock), (TOP_2, weather)])));
        assert_eq!(layout.widgets, Layout::FRESH.widgets);
        assert_eq!(layout.refused, [None; SLOTS]);
    }

    #[test]
    fn a_slot_the_state_leaves_out_or_fills_with_an_unknown_kind_is_empty() {
        let (clock, _) = sample_widgets();
        let layout = Layout::of(Some(&with(&[(TOP_1, clock), (TOP_2, Widget::Unknown)])));
        assert_eq!(layout.widgets[1], WidgetKind::None);
        assert_eq!(layout.refused, [None; SLOTS]);
    }

    #[test]
    fn a_kind_in_a_slot_that_cannot_draw_it_is_empty_and_refused() {
        let (clock, weather) = sample_widgets();
        let layout = Layout::of(Some(&with(&[(TOP_1, clock), (MIDDLE_2, weather)])));
        assert_eq!(layout.widgets[3], WidgetKind::None);
        assert_eq!(layout.refused[3], Some(WidgetKind::Weather));
        assert_eq!(layout.refused.iter().flatten().count(), 1);
        // The weather in a slot that cannot draw it has no forecast to show.
        assert!(weather_of(&with(&[(MIDDLE_2, weather)])).is_none());
    }

    #[test]
    fn a_calendar_is_drawn_in_any_middle_or_bottom_slot_and_in_no_top_one() {
        let state = sample_state();
        let calendar = Widget::Calendar(super::calendar(&state, 2).unwrap());
        let layout = Layout::of(Some(&with(&[
            (MIDDLE_1, calendar),
            (MIDDLE_2, calendar),
            (BOTTOM_4, calendar),
            (TOP_2, calendar),
        ])));
        let drawn: Vec<_> = (0..SLOTS)
            .filter(|&s| layout.widgets[s] == WidgetKind::Calendar)
            .collect();
        assert_eq!(drawn, [2, 3, 8]);
        assert_eq!(layout.refused[1], Some(WidgetKind::Calendar));
        // Its data follows the slot's number, and a slot that cannot draw it has none.
        let state = with(&[(MIDDLE_2, calendar), (TOP_2, calendar)]);
        assert!(super::calendar(&state, 3).is_some());
        assert!(super::calendar(&state, 2).is_none());
        assert!(super::calendar(&state, 1).is_none());
        assert!(super::calendar(&state, SLOTS).is_none());
    }

    #[test]
    fn a_layout_other_than_the_overview_leaves_every_slot_empty() {
        let (clock, weather) = sample_widgets();
        let mut state = with(&[(TOP_1, clock), (TOP_2, weather)]);
        state.layout = LayoutId(1);
        let layout = Layout::of(Some(&state));
        assert_eq!(layout.widgets, [WidgetKind::None; SLOTS]);
        assert_eq!(layout.refused, [None; SLOTS]);
        assert_eq!(layout.unknown, Some(LayoutId(1)));
        assert!(!layout.has_clock());
        assert!(super::clock(&state).is_none());
        assert!(weather_of(&state).is_none());
        assert_eq!(Layout::of(None).unknown, None);
    }

    #[test]
    fn ids_beyond_the_layout_are_left_out() {
        let (clock, _) = sample_widgets();
        let state = with(&[(SlotId(9), clock), (SlotId(200), clock)]);
        assert_eq!(Layout::of(Some(&state)).widgets, [WidgetKind::None; SLOTS]);
        assert!(super::clock(&state).is_none());
    }

    #[test]
    fn a_slot_filled_twice_draws_the_last_and_the_data_follows() {
        let (clock, weather) = sample_widgets();
        let state = with(&[(TOP_1, clock), (TOP_1, weather)]);
        let layout = Layout::of(Some(&state));
        assert_eq!(layout.widgets[0], WidgetKind::None);
        assert_eq!(layout.refused[0], Some(WidgetKind::Weather));
        assert!(super::clock(&state).is_none());
    }

    fn weather_of(state: &DashState<'_>) -> Option<Forecast> {
        super::weather(state)
    }
}
