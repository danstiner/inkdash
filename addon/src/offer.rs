//! What to offer a device next: a pure function of its report, the release, the house's language
//! and the `updates` setting. It only says what comes next; the caller does not ask again while
//! an offer stands, and logs what it is told when there is nothing to offer. When the device
//! takes the offer is its own business, except that a battery it reports as discharging and low
//! holds offers back; nothing here knows about its slot.

use std::fmt;

use icu_locale::fallback::{LocaleFallbackConfig, LocaleFallbackerWithConfig};
use icu_locale::{Locale as IcuLocale, LocaleFallbacker};
use icu_provider::DataLocale;
use protocol::{Battery, Held, Id, Report, Using};

use crate::release::{Image, Release};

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

impl std::fmt::Display for Updates {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Updates::Off => "off",
            Updates::Packs => "packs",
            Updates::All => "all",
        })
    }
}

/// What the add-on remembers of one device: the ids not to offer it again, because they failed
/// to verify or the device came back without them. Never a refusal: a device that said not now
/// or too large is offered the same id next time.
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

    pub fn is_empty(&self) -> bool {
        self.avoid.is_empty()
    }

    pub fn avoids(&self, id: Id) -> bool {
        self.avoid.contains(&id)
    }
}

/// Why nothing is offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    NoReport,
    Off,
    /// The device has what it should, and uses it.
    UpToDate,
    /// The pack is current, but the device's app is not the release's and is not being offered:
    /// `updates` is `packs`, or the app is avoided.
    AppDiffers,
    /// The device has not settled on what it holds.
    NotSettled,
    /// The device holds the pack and cannot use it: worth one error line.
    Unusable(Id),
    /// The device failed this id, or came back without it.
    Avoided(Id),
    /// The release has no pack for the house's language, nor for `en`: worth one warning.
    NoPack,
    /// The device reports a battery discharging under [`battery::UPDATE_MIN_PERCENT`]. It is
    /// offered again once it has charge; this is never a refusal.
    LowBattery,
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Why::NoReport => write!(f, "no report yet"),
            Why::Off => write!(f, "updates are off"),
            Why::UpToDate => write!(f, "up to date"),
            Why::AppDiffers => write!(f, "pack is current; the app differs and is not offered"),
            Why::NotSettled => write!(f, "the device is settling"),
            Why::Unusable(id) => write!(f, "the device holds pack {id} and cannot use it"),
            Why::Avoided(id) => write!(f, "not offering {id} again"),
            Why::NoPack => write!(f, "the release has no pack for the house's language"),
            Why::LowBattery => write!(f, "the battery is low and discharging"),
        }
    }
}

#[derive(Debug)]
pub enum Decision<'r> {
    Offer(&'r Image),
    Nothing(Why),
}

/// The tag as the fallback chain spells it, so spellings of one locale agree (`pt-br` and
/// `pt-BR`). `None` when the tag is not a locale.
pub fn locale_key(tag: &str) -> Option<String> {
    let fallbacker = LocaleFallbacker::new();
    locale_key_with(&fallbacker.for_config(LocaleFallbackConfig::default()), tag)
}

fn locale_key_with(fallbacker: &LocaleFallbackerWithConfig<'_>, tag: &str) -> Option<String> {
    let locale = IcuLocale::try_from_str(tag).ok()?;
    Some(
        fallbacker
            .fallback_for(DataLocale::from(&locale))
            .get()
            .to_string(),
    )
}

/// The pack for `language`: the first of its CLDR fallback chain (`pt-AO`, `pt-PT`, `pt`) that
/// the release has, then `en`. Tags that are not locales never match.
pub fn pick<'r>(release: &'r Release, language: &str) -> Option<&'r Image> {
    let fallbacker = LocaleFallbacker::new();
    let fallbacker = fallbacker.for_config(LocaleFallbackConfig::default());
    let key = |tag: &str| locale_key_with(&fallbacker, &tag.replace('_', "-"));
    let packs: Vec<(Option<String>, &Image)> = release
        .packs
        .iter()
        .map(|(tag, pack)| (key(tag.as_str()), pack))
        .collect();
    let find = |want: &str| {
        packs
            .iter()
            .find(|(k, _)| k.as_deref() == Some(want))
            .map(|&(_, pack)| pack)
    };
    if let Ok(locale) = IcuLocale::try_from_str(&language.replace('_', "-")) {
        let mut chain = fallbacker.fallback_for(DataLocale::from(&locale));
        loop {
            let step = chain.get().to_string();
            if step == "und" {
                break;
            }
            if let Some(pack) = find(&step) {
                return Some(pack);
            }
            chain.step();
        }
    }
    find("en")
}

/// What to offer a device that last reported `report`. A battery that is discharging under
/// [`battery::UPDATE_MIN_PERCENT`] holds back what would be offered.
///
/// The add-on keeps no memory of the hold: the decision is a function of the report. The device
/// holds with hysteresis and reports each flip, so the add-on hears when the device falls under
/// the lower mark. A device held at 32 % reports 32 %, which the add-on does not hold; the offer
/// stands, and the device's own guard waits until [`battery::UPDATE_RESUME_PERCENT`].
///
/// A device in an update boot is not held: it accepted its offer in a normal boot, its guard is
/// off there, and it takes no battery readings, so its report carries none.
pub fn decide<'r>(
    report: Option<&Report>,
    release: &'r Release,
    language: &str,
    updates: Updates,
    history: &History,
) -> Decision<'r> {
    let decision = next(report, release, language, updates, history);
    let updating = report.is_some_and(|r| r.using == Using::BuiltIn(protocol::Why::Updating));
    let low = !updating
        && matches!(
            report.and_then(|r| r.battery),
            Some(Battery::Discharging { percent }) if battery::too_low_to_update(percent)
        );
    match decision {
        Decision::Offer(_) if low => Decision::Nothing(Why::LowBattery),
        decision => decision,
    }
}

/// What to offer, whatever the battery.
fn next<'r>(
    report: Option<&Report>,
    release: &'r Release,
    language: &str,
    updates: Updates,
    history: &History,
) -> Decision<'r> {
    let Some(report) = report else {
        return Decision::Nothing(Why::NoReport);
    };
    if updates == Updates::Off {
        return Decision::Nothing(Why::Off);
    }
    let app = release.app.offer.id;
    // A device in an update boot is there to take a pack: it holds nothing the add-on can read
    // yet, and no app goes to it.
    if report.using == Using::BuiltIn(protocol::Why::Updating) {
        let Some(pack) = pick(release, language) else {
            return Decision::Nothing(Why::NoPack);
        };
        return if history.avoids(pack.offer.id) {
            Decision::Nothing(Why::Avoided(pack.offer.id))
        } else {
            Decision::Offer(pack)
        };
    }
    if updates == Updates::All && app != report.app && !history.avoids(app) {
        return Decision::Offer(&release.app);
    }
    let Some(pack) = pick(release, language) else {
        return Decision::Nothing(Why::NoPack);
    };
    let id = pack.offer.id;
    // The device is still reading its partition: what it holds is not yet known.
    if report.locale == Held::Checking || report.using == Using::BuiltIn(protocol::Why::NotSettled)
    {
        return Decision::Nothing(Why::NotSettled);
    }
    match (report.locale, report.using) {
        (Held::Header { id: held, .. }, using) if held == id => Decision::Nothing(match using {
            Using::Pack if report.app != app => Why::AppDiffers,
            Using::Pack => Why::UpToDate,
            Using::BuiltIn(_) => Why::Unusable(id),
        }),
        _ if history.avoids(id) => Decision::Nothing(Why::Avoided(id)),
        _ => Decision::Offer(pack),
    }
}

#[cfg(test)]
mod tests {
    use protocol::{AppSlot, Battery, Invalid, Kind, Offer, SlotState, Tag};

    use super::*;

    const APP: Id = Id::new([1; 16]);
    const OLD_APP: Id = Id::new([2; 16]);
    const EN: Id = Id::new([10; 16]);
    const DE: Id = Id::new([11; 16]);
    const PT: Id = Id::new([12; 16]);
    const PT_BR: Id = Id::new([13; 16]);
    const PT_PT: Id = Id::new([14; 16]);
    const ES: Id = Id::new([15; 16]);
    const ES_419: Id = Id::new([16; 16]);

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

    fn discharging(percent: u8) -> Option<Battery> {
        Some(Battery::Discharging { percent })
    }

    fn held(id: Id, tag: &str) -> Held {
        Held::Header {
            format: 1,
            tag: Tag::new(tag).unwrap(),
            id,
        }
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
            Row {
                no_report: true,
                ..row("no report", Nothing(Why::NoReport))
            },
            Row {
                report: Some(|r| r.app = OLD_APP),
                updates: Updates::Off,
                ..row("off, even with an old app", Nothing(Why::Off))
            },
            // Rule 2.
            Row {
                report: Some(|r| r.app = OLD_APP),
                ..row("a different app, all", App)
            },
            Row {
                report: Some(|r| r.app = OLD_APP),
                updates: Updates::Packs,
                ..row("a different app, packs only", Nothing(Why::AppDiffers))
            },
            Row {
                report: Some(|r| r.app = OLD_APP),
                avoid: &[APP],
                ..row("the app failed: on to packs", Nothing(Why::AppDiffers))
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
            // Rule 3: which pack.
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
                release: release(&[("en", EN), ("pt", PT), ("pt-PT", PT_PT)]),
                language: "pt-AO",
                ..row("pt-AO falls back to pt-PT before pt", Pack(PT_PT))
            },
            Row {
                release: release(&[("en", EN), ("pt", PT)]),
                language: "pt-AO",
                ..row("pt-AO falls back to pt without pt-PT", Pack(PT))
            },
            Row {
                release: release(&[("en", EN), ("es", ES), ("es-419", ES_419)]),
                language: "es-MX",
                ..row("es-MX falls back to es-419 before es", Pack(ES_419))
            },
            Row {
                release: release(&[("en", EN), ("es", ES), ("es-419", ES_419)]),
                language: "es-ES",
                ..row("es-ES is es, not es-419", Pack(ES))
            },
            Row {
                release: release(&[("en", EN), ("es", ES), ("es-419", ES_419)]),
                language: "es_mx",
                ..row("an underscore and lower case still fall back", Pack(ES_419))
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
            // Rule 3: the partition.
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
                report: Some(|r| r.using = Using::BuiltIn(protocol::Why::Guard)),
                ..row(
                    "holds it, guarded: one error line, no loop",
                    Nothing(Why::Unusable(EN)),
                )
            },
            Row {
                report: Some(|r| {
                    r.locale = held(DE, "de");
                    r.using = Using::BuiltIn(protocol::Why::Guard);
                }),
                ..row("holds another, guarded: the release's pack", Pack(EN))
            },
            Row {
                report: Some(|r| {
                    r.locale = held(DE, "de");
                    r.using = Using::BuiltIn(protocol::Why::Guard);
                }),
                avoid: &[EN],
                ..row(
                    "holds another, guarded, and the release's is avoided",
                    Nothing(Why::Avoided(EN)),
                )
            },
            Row {
                report: Some(|r| r.using = Using::BuiltIn(protocol::Why::Updating)),
                ..row("holds it, in an update boot: offered it", Pack(EN))
            },
            Row {
                report: Some(|r| r.locale = Held::Checking),
                ..row("checking the partition", Nothing(Why::NotSettled))
            },
            Row {
                report: Some(|r| {
                    r.locale = Held::Checking;
                    r.using = Using::BuiltIn(protocol::Why::Updating);
                }),
                ..row("an update boot has read nothing: offered", Pack(EN))
            },
            Row {
                report: Some(|r| {
                    r.app = OLD_APP;
                    r.locale = Held::Checking;
                    r.using = Using::BuiltIn(protocol::Why::Updating);
                }),
                language: "de",
                ..row("an update boot is offered no app", Pack(DE))
            },
            Row {
                updates: Updates::Packs,
                report: Some(|r| {
                    r.locale = Held::Checking;
                    r.using = Using::BuiltIn(protocol::Why::Updating);
                }),
                ..row("an update boot under packs", Pack(EN))
            },
            Row {
                report: Some(|r| {
                    r.locale = Held::Checking;
                    r.using = Using::BuiltIn(protocol::Why::Updating);
                }),
                avoid: &[EN],
                ..row(
                    "an update boot is not offered what it failed",
                    Nothing(Why::Avoided(EN)),
                )
            },
            Row {
                release: release(&[("de", DE)]),
                language: "fr",
                report: Some(|r| {
                    r.locale = Held::Checking;
                    r.using = Using::BuiltIn(protocol::Why::Updating);
                }),
                ..row("an update boot with no pack to give", Nothing(Why::NoPack))
            },
            Row {
                updates: Updates::Off,
                report: Some(|r| {
                    r.locale = Held::Checking;
                    r.using = Using::BuiltIn(protocol::Why::Updating);
                }),
                ..row("updates off, even in an update boot", Nothing(Why::Off))
            },
            Row {
                report: Some(|r| {
                    r.locale = held(DE, "de");
                    r.using = Using::BuiltIn(protocol::Why::NotSettled);
                }),
                ..row("another pack, not settled", Nothing(Why::NotSettled))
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
            // The battery.
            Row {
                report: Some(|r| {
                    r.locale = Held::Empty;
                    r.battery = discharging(29);
                }),
                ..row("a pack waits for a low battery", Nothing(Why::LowBattery))
            },
            Row {
                report: Some(|r| {
                    r.app = OLD_APP;
                    r.battery = discharging(29);
                }),
                ..row("an app waits for a low battery", Nothing(Why::LowBattery))
            },
            Row {
                report: Some(|r| {
                    r.locale = Held::Empty;
                    r.battery = Some(Battery::Charging);
                }),
                ..row("a low battery that is charging is offered", Pack(EN))
            },
            Row {
                report: Some(|r| {
                    r.locale = Held::Empty;
                    r.battery = discharging(30);
                }),
                ..row("30 percent discharging is offered", Pack(EN))
            },
            Row {
                report: Some(|r| {
                    r.app = OLD_APP;
                    r.battery = discharging(30);
                }),
                ..row("30 percent discharging is offered the app", App)
            },
            Row {
                report: Some(|r| {
                    r.locale = Held::Empty;
                    r.battery = None;
                }),
                ..row("no battery is offered", Pack(EN))
            },
            Row {
                report: Some(|r| r.battery = discharging(29)),
                ..row(
                    "nothing to offer is not a low battery",
                    Nothing(Why::UpToDate),
                )
            },
            Row {
                report: Some(|r| {
                    r.locale = Held::Empty;
                    r.using = Using::BuiltIn(protocol::Why::Updating);
                    r.battery = discharging(29);
                }),
                ..row("an update boot is not held for the battery", Pack(EN))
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
    fn a_low_battery_waits_and_is_not_a_refusal() {
        let release = full();
        let history = History::default();
        let mut report = report();
        report.locale = Held::Empty;
        report.battery = discharging(29);
        let low = || decide(Some(&report), &release, "en", Updates::All, &history);
        assert!(matches!(low(), Decision::Nothing(Why::LowBattery)));
        // Asking again changes nothing, and the history holds nothing.
        assert!(matches!(low(), Decision::Nothing(Why::LowBattery)));
        assert!(history.is_empty());
        // Once the device is plugged in, the same image is offered.
        report.battery = Some(Battery::Charging);
        assert_eq!(
            expect(decide(
                Some(&report),
                &release,
                "en",
                Updates::All,
                &history
            )),
            Expect::Pack(EN)
        );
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
