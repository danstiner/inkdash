# Power budget model. Units: floor in uA, per-event costs in uAh (at the 3.7 V battery).
CAP = 3000.0  # mAh
def mAs(x): return x / 3.6          # mA*s -> uAh
def J(x): return x / 3.7 / 3600 * 1e6  # joule at battery -> uAh

# ---- panel (same glass in every design) ----
P_PANEL = 0.380 / 0.75              # W at battery: 380 mW typ at the rails, 75 % PMIC efficiency
T_DU, T_GC = 0.26 + 0.06, 0.50 + 0.06   # s: drive time + rail ramp/discharge overhead
PANEL_DU = J(P_PANEL * T_DU)        # 12.2 uAh
PANEL_GC = J(P_PANEL * T_GC)        # 21.3 uAh (region GC16 at typical power)
PANEL_ART = J(2 * P_PANEL * T_GC)   # full-screen art at 2x typical
PANEL_ART_EPDIY = J(2 * P_PANEL * 1.5)

# ---- always-on common ----
BOARD = 10.0   # uA regulators, protection, RTC, load-switch leakage
PIR = 2.0      # uA EKMB 2 uA type
TOUCH_PRESENCE_mAh = 3.0 * 3.3     # 3 h/day in GT911 Green mode (3.3 mA); power-switched off otherwise
TOUCH_ACTIVE = mAs((8.0 - 3.3) * 1.0)  # extra for 1 s of Normal mode per touch

# ---- hosts (always-on side) ----
POLL = 9.0
C6 = 50 + 350 / POLL        # light sleep 50 uA + 350 uC per data poll
C5 = 100 + 390 / POLL
C5_PSRAM = C5 + 100         # PSRAM kept powered to hold the 4-bit screen
LM20 = 2.16 + 15.0 / POLL   # Nordic OpenThread table, nRF54LM20A DK
H20 = 30 + 25.0 / POLL      # estimate; no datasheet figure retrieved
ESP_DATA, ESP_TOUCH, ESP_ART = 2.7, 3.2, 100.0   # uAh radio per event
NRF_DATA, NRF_TOUCH, NRF_ART = 0.10, 0.12, 7.0

# ---- drivers ----
S3_ACT, P4_ACT, IT_ACT, U5_ACT = 120.0, 140.0, 54.0, 8.0   # mA while drawing
S3_DU_A = mAs(S3_ACT * (T_DU + 0.05))
S3_DU_B = mAs(50 * 0.15) + S3_DU_A
P4_DU_A = mAs(P4_ACT * (T_DU + 0.05))
P4_DU_B = mAs(60 * 0.20) + P4_DU_A
IT_DU_SLEEP = mAs(IT_ACT * (T_DU + 0.02))               # SYS_RUN 10 ms + region load
IT_DU_GATED = mAs(40 * 0.30) + mAs(IT_ACT * (T_GC + 0.02))  # boot 0.3 s, then a GC16-length drive
U5_DU = mAs(U5_ACT * (T_DU + 0.05))

D = []
NEAR = 3.0 / 24
def add(name, host, drv_floor, drv_du, host_du, panel_du, r_data, r_touch, art, lat, away=None, away_floor=None):
    f = drv_floor if away_floor is None else drv_floor * NEAR + away_floor * (1 - NEAR)
    D.append(dict(name=name, floor=host + f + BOARD + PIR, host=host, drv_floor=f,
                  drv_du=drv_du, host_du=host_du, panel_du=panel_du, r_data=r_data, r_touch=r_touch, art=art, lat=lat,
                  away=away))

S3_ART = PANEL_ART_EPDIY + mAs(S3_ACT * 2.0) + ESP_ART
P4_ART = PANEL_ART + mAs(P4_ACT * 0.8) + ESP_ART
IT_ART_E = PANEL_ART + mAs(IT_ACT * 1.1) + mAs(12) + ESP_ART
IT_ART_N = PANEL_ART + mAs(IT_ACT * 1.1) + mAs(12) + NRF_ART
U5_ART = PANEL_ART + mAs(U5_ACT * 5.0) + NRF_ART
HB = mAs(25 * 0.15)   # ESP brain awake 0.15 s per update in variation B
add("A: S3 + C6", C6, 600, S3_DU_A, 0, PANEL_DU, ESP_DATA, ESP_TOUCH, S3_ART, "20-35 / 300-350")
add("A: S3 + C5", C5, 600, S3_DU_A, 0, PANEL_DU, ESP_DATA, ESP_TOUCH, S3_ART, "20-35 / 300-350")
add("A: P4 + C6", C6, 350, P4_DU_A, 0, PANEL_DU, ESP_DATA, ESP_TOUCH, P4_ART, "20-35 / 300-350")
add("A: P4 + C5", C5, 350, P4_DU_A, 0, PANEL_DU, ESP_DATA, ESP_TOUCH, P4_ART, "20-35 / 300-350")
add("B: S3 + C6", C6, 7, S3_DU_B, HB, PANEL_DU, 2 * ESP_DATA, ESP_TOUCH, S3_ART, "60-450 / 350-750")
add("B: S3 + C5", C5_PSRAM, 7, S3_DU_B, HB, PANEL_DU, ESP_DATA, ESP_TOUCH, S3_ART, "60-450 / 350-750")
add("B: P4 + C6", C6, 12, P4_DU_B, HB, PANEL_DU, 2 * ESP_DATA, ESP_TOUCH, P4_ART, "100-450 / 400-750")
add("B: P4 + C5", C5_PSRAM, 12, P4_DU_B, HB, PANEL_DU, ESP_DATA, ESP_TOUCH, P4_ART, "100-450 / 400-750")
add("B: IT8951 gated + C6", C6, 0.5, IT_DU_GATED, HB, PANEL_GC, ESP_DATA, ESP_TOUCH, IT_ART_E, "200-400 / 750-1000")
add("B: IT8951 gated + C5", C5, 0.5, IT_DU_GATED, HB, PANEL_GC, ESP_DATA, ESP_TOUCH, IT_ART_E, "200-400 / 750-1000")
add("nRF54LM20 + STM32U5G9", LM20, 8.25, U5_DU, mAs(3 * 0.05), PANEL_DU, NRF_DATA, NRF_TOUCH, U5_ART, "20-35 / 300-350")
add("nRF54LM20A/B + IT8951 asleep (RAM kept)", LM20, 500, IT_DU_SLEEP, mAs(3 * 0.05), PANEL_DU, NRF_DATA, NRF_TOUCH, IT_ART_N, "35-50 / 300-370")
add("nRF54LM20A/B + IT8951 gated", LM20, 0.5, IT_DU_GATED, mAs(3 * 0.1), PANEL_GC, NRF_DATA, NRF_TOUCH, IT_ART_N, "200-400 / 750-1000")
add("nRF54H20 + IT8951 asleep (RAM kept)", H20, 500, IT_DU_SLEEP, mAs(6 * 0.05), PANEL_DU, NRF_DATA, NRF_TOUCH, IT_ART_N, "35-50 / 300-370")
add("nRF54H20 + IT8951 gated", H20, 0.5, IT_DU_GATED, mAs(6 * 0.1), PANEL_GC, NRF_DATA, NRF_TOUCH, IT_ART_N, "200-400 / 750-1000")

add("Hybrid: S3 + C6 (A near, B away)", C6, 600, S3_DU_A, 0, PANEL_DU, 2 * ESP_DATA, ESP_TOUCH, S3_ART, "20-35 / 300-350 near",
    away=(PANEL_DU, S3_DU_B + HB), away_floor=7)
add("Hybrid: S3 + C5 (A near, B away)", C5_PSRAM, 600, S3_DU_A, 0, PANEL_DU, ESP_DATA, ESP_TOUCH, S3_ART, "20-35 / 300-350 near",
    away=(PANEL_DU, S3_DU_B + HB), away_floor=7)
add("Hybrid: nRF54LM20A/B + IT8951 (asleep near, gated away)", LM20, 500, IT_DU_SLEEP, mAs(3 * 0.05), PANEL_DU, NRF_DATA, NRF_TOUCH, IT_ART_N, "35-50 / 300-370 near",
    away=(PANEL_GC, IT_DU_GATED + mAs(3 * 0.1)), away_floor=0.5)
add("Hybrid: nRF54H20 + IT8951 (asleep near, gated away)", H20, 500, IT_DU_SLEEP, mAs(6 * 0.05), PANEL_DU, NRF_DATA, NRF_TOUCH, IT_ART_N, "35-50 / 300-370 near",
    away=(PANEL_GC, IT_DU_GATED + mAs(6 * 0.1)), away_floor=0.5)

# ---- intermediate prototype: reTerminal E1003 (ESP32-S3 + IT8951 + GT911) + an ESP32-H2 dev board on J2 ----
# H2: always-on Thread sleepy end device and PIR input; wakes the S3 on GPIO 6. Estimates [U]: the H2's
# light-sleep floor and per-poll charge (no Espressif SED average published); E1003 deep sleep ~14 uA
# (Seeed, E series). The S3 is the IT8951's SPI host, so every update wakes it too.
H2 = 30 + 300 / POLL
E_S3_WAKE = mAs(50 * 0.15)                         # S3 boot from deep sleep
E_S3_WAIT_GATED = mAs(40 * (0.30 + T_GC + 0.02))   # S3 awake through the IT8951's boot and a GC16-length drive
E_S3_WAIT_WARM = mAs(40 * (T_DU + 0.05))           # S3 awake through a DU from the IT8951's Sleep
add("E1003 + H2: S3 deep sleep, IT8951 gated", H2, 14, IT_DU_GATED + E_S3_WAKE + E_S3_WAIT_GATED, 0, PANEL_GC,
    ESP_DATA, ESP_TOUCH, IT_ART_E, "450-700 / 1000-1300")
add("E1003 + H2 hybrid: S3 + IT8951 ready while near, off away", H2, 1100, IT_DU_SLEEP + E_S3_WAIT_WARM, 0, PANEL_DU,
    ESP_DATA, ESP_TOUCH, IT_ART_E, "35-50 / 300-370 near",
    away=(PANEL_GC, IT_DU_GATED + E_S3_WAKE + E_S3_WAIT_GATED), away_floor=14)

SC = {"S1": dict(clock=1440, data_drawn=100, data_rx=100, approach=0),
      "S2": dict(clock=288, data_drawn=100, data_rx=100, approach=0),
      "S3": dict(clock=180, data_drawn=13, data_rx=100, approach=10)}
TOUCHES = 30

def day(d, s, touch_presence=TOUCH_PRESENCE_mAh, panel_scale=1.0, drv_floor=None, host=None, extra_drv=0.0, panel_du=None):
    pdu = (d["panel_du"] if panel_du is None else panel_du) * panel_scale
    dh = d["drv_du"] + d["host_du"] + extra_drv
    upd = pdu + dh
    floor = d["floor"]
    if drv_floor is not None: floor += drv_floor - d["drv_floor"]
    if host is not None: floor += host - d["host"]
    n_sched = s["clock"] + s["data_drawn"]
    if d["away"] is None:
        n_near, n_away = n_sched + s["approach"], 0
        apdu, adh = pdu, dh
    else:
        apdu, adh = d["away"][0] * panel_scale, d["away"][1]
        if s["approach"]:   # S3: every redraw happens while near; each approach starts from the away state
            n_near, n_away = n_sched, s["approach"]
        else:
            n_near, n_away = n_sched * NEAR, n_sched * (1 - NEAR)
    touch = 2 * upd + d["r_touch"] + TOUCH_ACTIVE
    parts = dict(floor=floor * 24 / 1000, touchctl=touch_presence,
                 panel=((n_near + 2 * TOUCHES) * pdu + n_away * apdu) / 1000,
                 driver=((n_near + 2 * TOUCHES) * dh + n_away * adh) / 1000,
                 radio=(s["data_rx"] * d["r_data"] + TOUCHES * d["r_touch"]) / 1000,
                 art=d["art"] / 1000, touchact=TOUCHES * TOUCH_ACTIVE / 1000)
    tot = sum(parts.values())
    return tot / 24, parts, touch, upd

def life(ma):
    days = CAP / ma / 24
    if days < 3: return f"{days*24:.0f} h"
    return f"{days:.0f} d" if days < 90 else f"{days/30.4:.1f} mo"

if __name__ == "__main__":
    print(f"PANEL_DU {PANEL_DU:.1f}  PANEL_GC {PANEL_GC:.1f}  PANEL_ART {PANEL_ART:.1f}  EPDIY_ART {PANEL_ART_EPDIY:.1f}  TOUCH_ACTIVE {TOUCH_ACTIVE:.2f}")
    print(f"C6 {C6:.0f} C5 {C5:.0f} C5P {C5_PSRAM:.0f} LM20 {LM20:.2f} H20 {H20:.1f} H2 {H2:.0f}")
    print("\n| Design | Sleep floor µA | Panel µAh | Driver µAh | Host µAh | Radio/data µAh | Per update µAh | Per touch µAh | Art change µAh | Touch latency ms (first frame / done) |")
    print("|---|---|---|---|---|---|---|---|---|---|")
    for d in D:
        _, _, touch, upd = day(d, SC["S1"])
        print(f"| {d['name']} | {d['floor']:.0f} | {d['panel_du']:.1f} | {d['drv_du']:.1f} | {d['host_du']:.2f} | {d['r_data']:.2f} | {upd:.1f} | {touch:.1f} | {d['art']:.0f} | {d['lat']} |")
    print("\n| Design | S1 mA | S1 life | S2 mA | S2 life | S3 mA | S3 life |")
    print("|---|---|---|---|---|---|---|")
    for d in D:
        r = [day(d, SC[k])[0] for k in ("S1", "S2", "S3")]
        print(f"| {d['name']} | " + " | ".join(f"{x:.2f} | {life(x)}" for x in r) + " |")
    print("\nBreakdown mAh/day (floor, touch controller, panel, driver+host, radio, art, touch active):")
    for d in D:
        for k in ("S1", "S2", "S3"):
            ma, p, _, _ = day(d, SC[k])
            print(f"{d['name']:42s} {k} " + " ".join(f"{p[x]:6.2f}" for x in ("floor", "touchctl", "panel", "driver", "radio", "art", "touchact")) + f"  = {ma*24:6.2f} mAh/d {ma:.3f} mA")
    print("\nWithout the touch-controller presence line (GT911 off or negligible):")
    for d in D:
        r = [day(d, SC[k], touch_presence=0)[0] for k in ("S1", "S2", "S3")]
        print(f"| {d['name']} | " + " | ".join(f"{x:.2f} | {life(x)}" for x in r) + " |")
    print("\nSensitivity, mA for S1 / S2 / S3:")
    def row(label, name, **kw):
        d = next(x for x in D if x["name"] == name)
        r = [day(d, SC[k], **kw)[0] for k in ("S1", "S2", "S3")]
        print(f"| {label} | " + " / ".join(f"{x:.2f}" for x in r) + " | " + " / ".join(life(x) for x in r) + " |")
    row("A: S3 + C6, base (S3 light sleep 600 uA)", "A: S3 + C6")
    row("A: S3 + C6, S3 light sleep 380 uA (datasheet sum)", "A: S3 + C6", drv_floor=380)
    row("A: S3 + C6, S3 light sleep 1300 uA (worst board report)", "A: S3 + C6", drv_floor=1300)
    row("A: P4 + C6, P4 light sleep 175 uA", "A: P4 + C6", drv_floor=175)
    row("A: P4 + C6, P4 light sleep 1000 uA", "A: P4 + C6", drv_floor=1000)
    row("B: S3 + C6, base (C6 89 uA)", "B: S3 + C6")
    row("B: S3 + C6, C6 at 260 uA (220 uA board + polls)", "B: S3 + C6", host=260)
    row("B: S3 + C6, S3 boot 0.4 s instead of 0.15 s", "B: S3 + C6", extra_drv=mAs(50 * 0.25))
    row("LM20 + IT8951 asleep, base (500 uA)", "nRF54LM20A/B + IT8951 asleep (RAM kept)")
    row("LM20 + IT8951 asleep, 200 uA", "nRF54LM20A/B + IT8951 asleep (RAM kept)", drv_floor=200)
    row("LM20 + IT8951 asleep, 3000 uA", "nRF54LM20A/B + IT8951 asleep (RAM kept)", drv_floor=3000)
    row("LM20 + IT8951 gated, base (boot 0.3 s, GC16-length drive)", "nRF54LM20A/B + IT8951 gated")
    row("LM20 + IT8951 gated, prior state can be seeded (DU drive)", "nRF54LM20A/B + IT8951 gated", panel_du=PANEL_DU, extra_drv=-mAs(IT_ACT * (T_GC - T_DU)))
    row("LM20 + IT8951 gated, boot 1.0 s", "nRF54LM20A/B + IT8951 gated", extra_drv=mAs(40 * 0.7))
    row("LM20 + IT8951 gated, + full 4-bit screen reload each update (0.53 s)", "nRF54LM20A/B + IT8951 gated", extra_drv=mAs((IT_ACT + 3) * 0.53))
    for nm in ("A: S3 + C6", "B: S3 + C6", "nRF54LM20 + STM32U5G9", "nRF54LM20A/B + IT8951 gated"):
        row(f"{nm}, panel energy x0.33 (150 mW-class small-region draw)", nm, panel_scale=0.33)
        row(f"{nm}, panel energy x2 (Waveshare 1.2 W-class)", nm, panel_scale=2.0)
    for nm in ("B: S3 + C6", "nRF54LM20 + STM32U5G9", "nRF54LM20A/B + IT8951 gated"):
        row(f"{nm}, touch IC in Doze 0.78 mA while near", nm, touch_presence=3 * 0.78)
        row(f"{nm}, touch IC left in Sleep 95 uA all day + Green 3 h", nm, touch_presence=3 * 3.3 + 21 * 0.095)
    # rM2
    print("\nrM2 today: 119 mA ->", life(119), "(2715 mAh measured full charge:", f"{2715/119:.0f} h)")
    print("self-discharge 2 %/month of 3000 mAh =", f"{3000*0.02/730*1000:.0f} uA equivalent")
    for k, clock in (("S1", 1440), ("S2", 288)):
        mAh = 0.5 * 24 + clock * 0.075 + 96 * 0.5 + 30 * 0.5
        print(f"rM2 suspend {k}: {mAh:.0f} mAh/d = {mAh/24:.2f} mA -> {life(mAh/24)}  (floor 12, clock {clock*0.075:.0f}, fetch 48, touch-wakes 15)")
    mAh = 0.5 * 24 + 96 * 0.5 + 30 * 0.5 + 1 * 0.5
    print(f"rM2 suspend, no clock: {mAh:.0f} mAh/d = {mAh/24:.2f} mA -> {life(mAh/24)}")
