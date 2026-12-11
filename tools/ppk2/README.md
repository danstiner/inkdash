# ppk2

Records a Nordic Power Profiler Kit II and reports charge and energy per phase of a run, for the E1003's 3000 mAh battery.

## Wiring

Put the PPK2 in the battery path: remove the battery, then connect the PPK2's VOUT to the board's battery input and its GND to the board's ground, with the PPK2 in source-meter mode so it stands in for the cell at the voltage you set (`--mv`, 3700 to 4200). The board's own USB supply must be unplugged during a capture, or it feeds the board around the PPK2. The PPK2's own USB cable goes to the Mac.

## Commands

```
cargo run -p ppk2 -- list
cargo run -p ppk2 -- record --port <data port> --mv 3700 --seconds 60 --out out/run.ppk2
cargo run -p ppk2 -- report out/run.ppk2 --phases out/phases.txt --marker-ms 12000 --rise-ua 20000
```

`list` shows ports with the PPK2's USB IDs (1915:c00a) without opening them. The PPK2 appears as two ports; the data port is the second.

`record` has no default port. It stops after `--seconds` or on Ctrl-C, then switches the supply off. The file holds the voltage and sample rate in a 16-byte header, then 5-byte records: mean microamps over `--decimate` samples (10 by default, so 10 kHz) and the digital inputs seen high in that window.

`report` prints, per phase, duration, mean and peak current, charge (mAs and µAh) and energy (mJ), then the whole run's mean current and how long 3000 mAh (`--capacity-mah`) lasts at it. Peaks are of the stored means.

## Phases

A phase file has lines of `start_ms end_ms name`, in device time (ms since boot, as in the log). Align it with the capture one of two ways:

- `--offset-ms N` adds N to every phase time to give capture time.
- `--marker-ms M --rise-ua X` finds the first rise of the current through X µA and takes it to be device time M, for a step the log marks (the panel powering on, for example).

Without either, phase times are taken as milliseconds from the start of the capture.

## Where the protocol comes from

Nordic's public PPK2 sources (the nRF Connect Power Profiler app) and the open `ppk2-api-python`, read as references; the code here is our own. From them: USB IDs 1915:c00a; the command bytes (metadata 0x19, regulator 0x0D, power mode 0x11, device power 0x0C, start 0x06, stop 0x07); the voltage encoding; the calibration text (`R`, `O`, `S`, `I`, `UG`, `GS`, `GI` per range 0 to 4, ending in `END`); the 4-byte little-endian sample word at 100 kHz (14-bit ADC, 3-bit range, 8 digital inputs in the top byte); and the current formula. None of this has run against a device yet. Not implemented: the device's spike filter after a range switch, and the 6-bit sample counter some sources describe for spotting lost samples.
