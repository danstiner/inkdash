//! The buttons of the actions widget.

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::list::{Fields, List, within};

/// The most buttons in an actions widget: what a bottom slot holds side by side.
pub const ACTIONS_MAX: usize = 3;

/// The most bytes of a switch's name.
pub const SWITCH_NAME_MAX: usize = 16;

/// The buttons of an actions widget, left to right.
pub type Actions<'a> = List<'a, Action<'a>, ACTIONS_MAX>;

/// One button: `[kind]`, then the fields its kind has. A kind this build does not know reads as
/// `Unknown`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action<'a> {
    /// Opens the cookbook.
    Cook,
    /// `[1, id, icon, on, name]`.
    Switch(Switch<'a>),
    Unknown,
}

/// Something of the home's that is on or off: a light, a plug, a vacuum that is on while it
/// cleans. A tap asks for the other state, with
/// [`RequestKind::SetSwitch`](crate::RequestKind::SetSwitch).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switch<'a> {
    /// Names the switch in a request. The add-on gives each its own, the same in every state.
    pub id: u32,
    pub icon: SwitchIcon,
    pub on: bool,
    /// At most [`SWITCH_NAME_MAX`] bytes.
    pub name: &'a str,
}

/// What a switch's button draws. One this build does not know reads as `Unknown`, and its
/// button has its name alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchIcon {
    Bulb,
    Vacuum,
    Unknown,
}

const KIND_COOK: u64 = 0;
const KIND_SWITCH: u64 = 1;
/// What `Unknown` is written as. No reader knows it, so it reads back as `Unknown`.
const KIND_UNKNOWN: u64 = u16::MAX as u64;

impl<C> Encode<C> for Action<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        match self {
            Action::Cook => e.array(1)?.u64(KIND_COOK)?,
            Action::Unknown => e.array(1)?.u64(KIND_UNKNOWN)?,
            Action::Switch(switch) => {
                within(switch.name, SWITCH_NAME_MAX, "name too long")
                    .map_err(encode::Error::message)?;
                let icon = match switch.icon {
                    SwitchIcon::Bulb => 0,
                    SwitchIcon::Vacuum => 1,
                    SwitchIcon::Unknown => u8::MAX,
                };
                e.array(5)?.u64(KIND_SWITCH)?.u32(switch.id)?.u8(icon)?;
                e.bool(switch.on)?.str(switch.name)?
            }
        };
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Action<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let mut f = Fields::open(d, "action is short")?;
        let start = d.position();
        let action = match f.read::<u64>(d)? {
            KIND_COOK => Action::Cook,
            KIND_SWITCH => {
                let switch = Switch {
                    id: f.read(d)?,
                    icon: match f.read::<u8>(d)? {
                        0 => SwitchIcon::Bulb,
                        1 => SwitchIcon::Vacuum,
                        _ => SwitchIcon::Unknown,
                    },
                    on: f.read(d)?,
                    name: f.read(d)?,
                };
                within(switch.name, SWITCH_NAME_MAX, "name too long")
                    .map_err(|why| decode::Error::message(why).at(start))?;
                Action::Switch(switch)
            }
            _ => Action::Unknown,
        };
        f.close(d)?;
        Ok(action)
    }
}
