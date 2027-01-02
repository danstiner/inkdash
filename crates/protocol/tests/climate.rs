use protocol::weather::page::Figure;
use protocol::{Climate, Running, Widget};

/// `[7, [66, 60, 80, [68, 74], 1, [["Humidity", "38%"]]]]`.
const WIDGET: [u8; 30] = [
    0x82, 0x07, 0x86, 0x18, 0x42, 0x18, 0x3c, 0x18, 0x50, 0x82, 0x18, 0x44, 0x18, 0x4a, 0x01, 0x81,
    0x82, 0x68, b'H', b'u', b'm', b'i', b'd', b'i', b't', b'y', 0x63, b'3', b'8', b'%',
];

#[test]
fn a_climate_reads_back_with_these_bytes_and_a_scale_that_falls_is_refused() {
    let readings = [Figure {
        label: "Humidity",
        value: "38%",
    }];
    let climate = Climate {
        temperature: Some(66),
        low: 60,
        high: 80,
        targets: [68, 74][..].into(),
        running: Running::Heating,
        readings: readings[..].into(),
    };
    let widget = Widget::Climate(climate);
    assert_eq!(minicbor::to_vec(widget).unwrap(), WIDGET);
    assert_eq!(minicbor::decode::<Widget>(&WIDGET).unwrap(), widget);
    let falls = Widget::Climate(Climate { low: 80, ..climate });
    assert!(minicbor::to_vec(falls).is_err());
}
