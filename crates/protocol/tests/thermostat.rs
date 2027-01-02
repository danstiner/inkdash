use protocol::weather::page::Figure;
use protocol::{Temperature, Thermostat, ThermostatState, Widget};

/// `[7, [660, 600, 800, 680, 740, 1, [["Humidity", "38%"]]]]`.
const WIDGET: [u8; 34] = [
    0x82, 0x07, 0x87, 0x19, 0x02, 0x94, 0x19, 0x02, 0x58, 0x19, 0x03, 0x20, 0x19, 0x02, 0xa8, 0x19,
    0x02, 0xe4, 0x01, 0x81, 0x82, 0x68, b'H', b'u', b'm', b'i', b'd', b'i', b't', b'y', 0x63, b'3',
    b'8', b'%',
];

#[test]
fn a_thermostat_reads_back_with_these_bytes() {
    let readings = [Figure {
        label: "Humidity",
        value: "38%",
    }];
    let thermostat = Thermostat {
        temperature: Some(Temperature(660)),
        scale_low: Temperature(600),
        scale_high: Temperature(800),
        heat_setpoint: Some(Temperature(680)),
        cool_setpoint: Some(Temperature(740)),
        state: ThermostatState::Heating,
        readings: readings[..].into(),
    };
    let widget = Widget::Thermostat(thermostat);
    assert_eq!(minicbor::to_vec(widget).unwrap(), WIDGET);
    assert_eq!(minicbor::decode::<Widget>(&WIDGET).unwrap(), widget);

    // A later add-on may name a state this build does not draw.
    let mut later = WIDGET;
    later[18] = 9;
    let idle = Widget::Thermostat(Thermostat {
        state: ThermostatState::Idle,
        ..thermostat
    });
    assert_eq!(minicbor::decode::<Widget>(&later).unwrap(), idle);

    let falls = Widget::Thermostat(Thermostat {
        scale_low: Temperature(800),
        ..thermostat
    });
    assert!(minicbor::to_vec(falls).is_err());
}
