//! What to offer a device next: a pure function of its report, the release, the house's language
//! and the `updates` setting. It only says what comes next; the caller does not ask again while
//! an offer is in flight, and logs what it is told when there is nothing to offer.

use std::fmt;

use protocol::{Held, Id, Report, SlotState, Using};

use crate::release::{Image, Release};

/// Below this, and not charging, a device is offered nothing.
pub const MIN_BATTERY: u8 = 20;

/// The most ids a device's history keeps; the oldest goes first.
const HISTORY: usize = 8;

/// The `updates` setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Updates {
    Off,
    /// Locale packs only.
    Packs,
    /// Packs and the app.
    All,
}

/// What the add-on remembers of one device: the ids not to offer it again, because it refused
/// them, failed them or came back without them. The caller decides which outcomes count.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    avoid: Vec<Id>,
}

impl History {
    pub fn avoid(&mut self, id: Id) {
        if !self.avoid.contains(&id) {
            if self.avoid.len() == HISTORY {
                self.avoid.remove(0);
            }
            self.avoid.push(id);
        }
    }

    pub fn avoids(&self, id: Id) -> bool {
        self.avoid.contains(&id)
    }
}

/// Why nothing is offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    NoReport,
    /// The app is not confirmed yet.
    Pending,
    Off,
    LowBattery,
    /// The device has what it should, and uses it.
    UpToDate,
    /// The device holds the pack but has not settled on it, or is writing it.
    NotSettled,
    /// The device holds the pack and cannot use it: worth one error line.
    Unusable(Id),
    /// The device refused, failed or came back without this pack.
    Avoided(Id),
    /// The release has no pack for the house's language, nor for `en`: worth one warning.
    NoPack,
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Why::NoReport => write!(f, "no report yet"),
            Why::Pending => write!(f, "the app is pending"),
            Why::Off => write!(f, "updates are off"),
            Why::LowBattery => write!(f, "the battery is low"),
            Why::UpToDate => write!(f, "up to date"),
            Why::NotSettled => write!(f, "the device is settling or updating"),
            Why::Unusable(id) => write!(f, "the device holds pack {id} and cannot use it"),
            Why::Avoided(id) => write!(f, "not offering {id} again"),
            Why::NoPack => write!(f, "the release has no pack for the house's language"),
        }
    }
}

#[derive(Debug)]
pub enum Decision<'r> {
    Offer(&'r Image),
    Nothing(Why),
}

/// The pack for `language` in the release: the exact tag, then the language alone, then `en`.
pub fn pick<'r>(release: &'r Release, language: &str) -> Option<&'r Image> {
    let base = language.split(['-', '_']).next().unwrap_or(language);
    [language, base, "en"].into_iter().find_map(|want| {
        release
            .packs
            .iter()
            .find(|(tag, _)| tag.as_str().eq_ignore_ascii_case(want))
            .map(|(_, pack)| pack)
    })
}

/// What to offer a device that last reported `report`.
pub fn decide<'r>(
    report: Option<&Report>,
    release: &'r Release,
    language: &str,
    updates: Updates,
    history: &History,
) -> Decision<'r> {
    let Some(report) = report else {
        return Decision::Nothing(Why::NoReport);
    };
    if report.state == SlotState::Pending {
        return Decision::Nothing(Why::Pending);
    }
    if updates == Updates::Off {
        return Decision::Nothing(Why::Off);
    }
    if report
        .battery
        .is_some_and(|b| b.percent < MIN_BATTERY && !b.charging)
    {
        return Decision::Nothing(Why::LowBattery);
    }
    let app = release.app.offer.id;
    if updates == Updates::All && app != report.app && !history.avoids(app) {
        return Decision::Offer(&release.app);
    }
    let Some(pack) = pick(release, language) else {
        return Decision::Nothing(Why::NoPack);
    };
    let id = pack.offer.id;
    match (report.locale, report.using) {
        (Held::Header { id: held, .. }, using) if held == id => Decision::Nothing(match using {
            Using::Pack => Why::UpToDate,
            Using::BuiltIn(protocol::Why::Updating | protocol::Why::NotSettled) => Why::NotSettled,
            Using::BuiltIn(_) => Why::Unusable(id),
        }),
        _ if history.avoids(id) => Decision::Nothing(Why::Avoided(id)),
        _ => Decision::Offer(pack),
    }
}

#[cfg(test)]
mod tests {
    use protocol::{AppSlot, Battery, Invalid, Kind, Offer, Tag};

    use super::*;

    const APP: Id = Id::new([1; 16]);
    const OLD_APP: Id = Id::new([2; 16]);
    const EN: Id = Id::new([10; 16]);
    const DE: Id = Id::new([11; 16]);
    const PT: Id = Id::new([12; 16]);
    const PT_BR: Id = Id::new([13; 16]);

    fn image(kind: Kind, id: Id) -> Image {
        Image {
            offer: Offer { kind, id, size: 1 },
            bytes: vec![0],
        }
    }

    fn release(packs: &[(&str, Id)]) -> Release {
        Release {
            app: image(Kind::App, APP),
            version: "test".into(),
            packs: packs
                .iter()
                .map(|(t, id)| (Tag::new(t).unwrap(), image(Kind::Locale, *id)))
                .collect(),
        }
    }

    fn full() -> Release {
        release(&[("en", EN), ("de", DE), ("pt", PT), ("pt-BR", PT_BR)])
    }

    /// A healthy device on the release's app, holding and using English.
    fn report() -> Report {
        Report {
            slot: AppSlot::Ota0,
            state: SlotState::Confirmed,
            app: APP,
            locale: held(EN, "en"),
            using: Using::Pack,
            battery: None,
        }
    }

    fn held(id: Id, tag: &str) -> Held {
        Held::Header {
            format: 1,
            tag: Tag::new(tag).unwrap(),
            id,
        }
    }

    fn battery(percent: u8, charging: bool) -> Option<Battery> {
        Some(Battery { percent, charging })
    }

    /// What a row expects.
    #[derive(Debug, PartialEq)]
    enum Expect {
        Nothing(Why),
        App,
        Pack(Id),
    }

    fn expect(d: Decision<'_>) -> Expect {
        match d {
            Decision::Nothing(why) => Expect::Nothing(why),
            Decision::Offer(i) if i.offer.kind == Kind::App => Expect::App,
            Decision::Offer(i) => Expect::Pack(i.offer.id),
        }
    }

    struct Row {
        name: &'static str,
        report: Option<fn(&mut Report)>,
        no_report: bool,
        release: Release,
        language: &'static str,
        updates: Updates,
        avoid: &'static [Id],
        want: Expect,
    }

    fn row(name: &'static str, want: Expect) -> Row {
        Row {
            name,
            report: None,
            no_report: false,
            release: full(),
            language: "en",
            updates: Updates::All,
            avoid: &[],
            want,
        }
    }

    #[test]
    fn the_offer_table() {
        use Expect::*;
        let rows = vec![
            // Rule 1.
            Row {
                no_report: true,
                ..row("no report", Nothing(Why::NoReport))
            },
            Row {
                report: Some(|r| r.state = SlotState::Pending),
                release: full(),
                ..row("pending app", Nothing(Why::Pending))
            },
            Row {
                report: Some(|r| r.app = OLD_APP),
                updates: Updates::Off,
                ..row("off, even with an old app", Nothing(Why::Off))
            },
            Row {
                report: Some(|r| {
                    r.state = SlotState::Pending;
                    r.app = OLD_APP;
                }),
                ..row("pending beats a different app", Nothing(Why::Pending))
            },
            Row {
                report: Some(|r| r.state = SlotState::NoRollbackState),
                language: "de",
                ..row("no rollback state is not pending", Pack(DE))
            },
            // Rule 2.
            Row {
                report: Some(|r| r.battery = battery(19, false)),
                language: "de",
                ..row("battery under 20", Nothing(Why::LowBattery))
            },
            Row {
                report: Some(|r| r.battery = battery(20, false)),
                language: "de",
                ..row("battery at 20", Pack(DE))
            },
            Row {
                report: Some(|r| r.battery = battery(3, true)),
                language: "de",
                ..row("low but charging", Pack(DE))
            },
            Row {
                report: Some(|r| {
                    r.battery = battery(5, false);
                    r.app = OLD_APP;
                }),
                ..row(
                    "low battery holds back the app too",
                    Nothing(Why::LowBattery),
                )
            },
            Row {
                language: "de",
                ..row("no battery reported", Pack(DE))
            },
            // Rule 3.
            Row {
                report: Some(|r| r.app = OLD_APP),
                ..row("a different app, all", App)
            },
            Row {
                report: Some(|r| r.app = OLD_APP),
                updates: Updates::Packs,
                ..row("a different app, packs only", Nothing(Why::UpToDate))
            },
            Row {
                report: Some(|r| r.app = OLD_APP),
                avoid: &[APP],
                ..row(
                    "the app was refused or failed: on to packs",
                    Nothing(Why::UpToDate),
                )
            },
            Row {
                report: Some(|r| r.app = OLD_APP),
                avoid: &[APP],
                language: "de",
                ..row("the app is avoided, the pack is offered", Pack(DE))
            },
            Row {
                report: Some(|r| r.app = OLD_APP),
                language: "de",
                ..row("the app comes before the pack", App)
            },
            Row {
                language: "de",
                ..row("same app, all: pack only", Pack(DE))
            },
            // Rule 4: which pack.
            Row {
                language: "pt-BR",
                ..row("the exact tag", Pack(PT_BR))
            },
            Row {
                language: "pt-PT",
                ..row("then the language", Pack(PT))
            },
            Row {
                language: "PT-br",
                ..row("tags compare without case", Pack(PT_BR))
            },
            Row {
                language: "pt_PT",
                ..row("an underscore splits too", Pack(PT))
            },
            Row {
                report: Some(|r| {
                    r.locale = held(DE, "de");
                }),
                language: "fr",
                ..row("then en", Pack(EN))
            },
            Row {
                release: release(&[("de", DE)]),
                language: "fr",
                ..row("no pack, no en", Nothing(Why::NoPack))
            },
            Row {
                release: release(&[]),
                ..row("a release without packs", Nothing(Why::NoPack))
            },
            // Rule 4: the partition.
            Row {
                language: "en",
                ..row("holds it and uses it", Nothing(Why::UpToDate))
            },
            Row {
                report: Some(|r| r.locale = Held::Empty),
                ..row("empty partition", Pack(EN))
            },
            Row {
                report: Some(|r| r.locale = Held::Invalid(Invalid::Hash)),
                ..row("invalid partition", Pack(EN))
            },
            Row {
                report: Some(|r| r.locale = held(DE, "de")),
                ..row("holds another pack", Pack(EN))
            },
            Row {
                report: Some(|r| r.using = Using::BuiltIn(protocol::Why::BadFont)),
                ..row("holds it, cannot use it", Nothing(Why::Unusable(EN)))
            },
            Row {
                report: Some(|r| r.using = Using::BuiltIn(protocol::Why::Format)),
                ..row(
                    "holds it in a format it cannot read",
                    Nothing(Why::Unusable(EN)),
                )
            },
            Row {
                report: Some(|r| r.using = Using::BuiltIn(protocol::Why::NotSettled)),
                ..row("holds it, not settled", Nothing(Why::NotSettled))
            },
            Row {
                report: Some(|r| r.using = Using::BuiltIn(protocol::Why::Updating)),
                ..row("holds it, updating", Nothing(Why::NotSettled))
            },
            Row {
                report: Some(|r| r.locale = Held::Empty),
                avoid: &[EN],
                ..row(
                    "a pack it failed is not offered again",
                    Nothing(Why::Avoided(EN)),
                )
            },
            Row {
                report: Some(|r| {
                    r.locale = Held::Empty;
                    r.using = Using::BuiltIn(protocol::Why::NoPack);
                }),
                avoid: &[DE],
                ..row("another pack's failure does not matter", Pack(EN))
            },
            Row {
                updates: Updates::Packs,
                report: Some(|r| r.locale = Held::Empty),
                ..row("packs offers a pack", Pack(EN))
            },
        ];
        for row in rows {
            let mut report = report();
            if let Some(change) = row.report {
                change(&mut report);
            }
            let mut history = History::default();
            row.avoid.iter().for_each(|&id| history.avoid(id));
            let report = (!row.no_report).then_some(&report);
            let got = expect(decide(
                report,
                &row.release,
                row.language,
                row.updates,
                &history,
            ));
            assert_eq!(got, row.want, "{}", row.name);
        }
    }

    #[test]
    fn the_history_keeps_the_latest_few_ids() {
        let mut history = History::default();
        for n in 0..=HISTORY as u8 {
            history.avoid(Id::new([n; 16]));
            history.avoid(Id::new([n; 16]));
        }
        assert!(!history.avoids(Id::new([0; 16])));
        assert!(history.avoids(Id::new([1; 16])));
        assert!(history.avoids(Id::new([HISTORY as u8; 16])));
        assert_eq!(history.avoid.len(), HISTORY);
    }
}
